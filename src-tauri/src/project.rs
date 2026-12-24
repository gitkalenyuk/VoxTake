//! Project folder: project.json, takes/, trash/, raw/, final.wav

use crate::settings::write_atomic;
use crate::take::{Metrics, Verdict};
use crate::text::Phrase;
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Seconds in the original WAV. Editing never mutates the recording.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ClipEdit {
    pub start: f32,
    pub end: f32,
    pub cut_repeats: bool,
}

impl ClipEdit {
    pub fn validate(&self, seconds: f32, cuts: &[(f32, f32)]) -> Result<()> {
        ensure!(self.start.is_finite() && self.end.is_finite()
            && self.start >= 0. && self.end <= seconds + 0.0001 && self.start < self.end,
            "Перевір початок і кінець фрагмента");
        let mut length = self.end - self.start;
        if self.cut_repeats {
            let mut sorted = cuts.to_vec();
            sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut pos = self.start;
            for (a, b) in sorted {
                let end = b.min(self.end);
                length -= (end - a.max(pos)).max(0.);
                pos = pos.max(end);
            }
        }
        ensure!(length + 0.0001 >= 0.05_f32.min(seconds), "Залиш щонайменше 0,05 с звуку після вирізання повторів");
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClipOrigin {
    /// Opaque session id. No file or backup is required to reproduce timing.
    pub session: String,
    pub start: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TakeMeta {
    pub id: String,
    pub phrase: usize,
    /// file name inside takes/ or trash/
    pub file: String,
    pub good: bool,
    /// A renamed or removed WAV must not count towards export coverage.
    #[serde(default, skip_deserializing)]
    pub missing: bool,
    /// Keep a recording after a rewrite, but require a new explicit selection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edit: Option<ClipEdit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<ClipOrigin>,
    /// Hand-selected audio from a local backup. It has no recognition score.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovered: Option<crate::recordings::Segment>,
    /// chosen by the user (hotkey or take editor)
    pub forced: bool,
    pub verdict: Verdict,
    pub metrics: Metrics,
    /// repeated readings to remove, seconds inside the take
    pub cuts: Vec<(f32, f32)>,
    pub heard: String,
    pub created: String,
}

impl TakeMeta {
    fn rank(&self) -> (bool, bool, u32) {
        (self.forced, self.recovered.is_none(), self.verdict.score)
    }

    pub fn eligible(&self) -> bool {
        self.good && !self.missing && self.previous_text.is_none()
    }

    pub fn automatic_edit(&self, seconds: f32) -> ClipEdit {
        let start = (self.metrics.speech_start - 0.01).clamp(0., seconds);
        let end = (self.metrics.speech_end + 0.02).clamp(start, seconds);
        if end - start < 0.05 {
            return ClipEdit { start: 0., end: seconds, cut_repeats: true };
        }
        ClipEdit { start, end, cut_repeats: true }
    }

    pub fn active_edit(&self, seconds: f32) -> ClipEdit {
        self.edit.unwrap_or_else(|| self.automatic_edit(seconds))
    }
}

/// A hidden line and its original files. The archive is kept in script order.
/// `at` is the number of visible lines to the left, so adjacent archived lines
/// can be restored in either order, even after inserting other lines.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchivedPhrase {
    pub id: String,
    pub at: usize,
    pub text: String,
    pub takes: Vec<TakeMeta>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Project {
    pub name: String,
    pub dir: PathBuf,
    pub text: String,
    pub style_id: String,
    pub language: String,
    pub phrases: Vec<Phrase>,
    pub takes: Vec<TakeMeta>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub archived_phrases: Vec<ArchivedPhrase>,
    pub created: String,
    #[serde(default)]
    pub final_file: Option<String>,
    #[serde(default)]
    pub final_srt: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProjectSummary {
    pub name: String,
    pub dir: PathBuf,
    pub phrases: usize,
    pub covered: usize,
    pub created: String,
    /// UTC Unix milliseconds from the project file. Older projects need no migration.
    pub updated: Option<i64>,
    pub has_final: bool,
    pub style_id: String,
    pub language: String,
    pub takes_count: usize,
    pub avg_score: Option<u32>,
}

pub fn sanitize(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' || c == '_' { c } else { '_' })
        .collect();
    let s: String = s.trim().chars().take(60).collect();
    let s = s.trim_end();
    let upper = s.to_ascii_uppercase();
    if s.is_empty() {
        "project".into()
    } else if matches!(upper.as_str(), "AUX" | "NUL" | "CON" | "PRN")
        || ((upper.starts_with("COM") || upper.starts_with("LPT")) && upper.len() == 4 && upper.as_bytes()[3].is_ascii_digit())
    {
        format!("_{s}")
    } else {
        s.into()
    }
}

impl Project {
    pub fn create(root: &Path, name: &str, text: String, style_id: String, language: String, phrases: Vec<Phrase>) -> Result<Self> {
        ensure!(!name.trim().is_empty(), "Вкажи назву проєкту");
        ensure!(!phrases.is_empty() && phrases.iter().all(|p| !p.words.is_empty()), "Кожна фраза має містити слова");
        let base = sanitize(name);
        std::fs::create_dir_all(root)?;
        let mut n = 1;
        let dir = loop {
            let candidate = root.join(if n == 1 { base.clone() } else { format!("{base} {n}") });
            match std::fs::create_dir(&candidate) {
                Ok(()) => break candidate,
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => n += 1,
                Err(err) => return Err(err.into()),
            }
        };
        for sub in ["takes", "trash", "raw"] {
            std::fs::create_dir_all(dir.join(sub))?;
        }
        let p = Project {
            name: name.trim().to_string(),
            dir,
            text,
            style_id,
            language,
            phrases,
            takes: vec![],
            archived_phrases: vec![],
            created: chrono::Local::now().to_rfc3339(),
            final_file: None,
            final_srt: None,
        };
        p.save()?;
        Ok(p)
    }

    pub(crate) fn read(dir: &Path) -> Result<Self> {
        for item in ["project.json", "takes", "trash", "raw"] {
            ensure!(!dir.join(item).is_symlink(), "Очікується файл або папка проєкту замість посилання: {item}");
        }
        let mut p: Project = serde_json::from_str(&std::fs::read_to_string(dir.join("project.json"))?)?;
        p.dir = dir.to_path_buf();
        ensure!(!p.phrases.is_empty(), "У проєкті немає фраз");
        for (i, phrase) in p.phrases.iter_mut().enumerate() {
            phrase.idx = i;
            ensure!(!phrase.words.is_empty(), "У фразі {} немає слів", i + 1);
        }
        let mut ids = std::collections::HashSet::new();
        let mut files = std::collections::HashSet::new();
        ensure!(p.takes.iter().all(|t| t.phrase < p.phrases.len()), "Дубль без фрази");
        let mut lines = std::collections::HashSet::new();
        let mut last = 0;
        for line in &p.archived_phrases {
            ensure!(!line.id.is_empty() && lines.insert(&line.id) && (last..=p.phrases.len()).contains(&line.at)
                && !line.text.trim().is_empty(), "Пошкоджено архів фраз");
            last = line.at;
        }
        for t in p.takes.iter_mut().chain(p.archived_phrases.iter_mut().flat_map(|line| &mut line.takes)) {
            ensure!(!t.id.is_empty() && ids.insert(t.id.clone()) && files.insert(t.file.to_lowercase()), "Дубль має повторюваний ідентифікатор або файл");
            ensure!(Path::new(&t.file).file_name() == Some(t.file.as_ref()) && !t.file.contains(['/', '\\', ':'])
                && t.file.to_ascii_lowercase().ends_with(".wav"), "Некоректна назва файлу дубля");
            let path = dir.join(if t.good { "takes" } else { "trash" }).join(&t.file);
            t.missing = !path.symlink_metadata().is_ok_and(|m| m.is_file());
            if t.edit.is_none() {
                crate::take::protect_speech_edges(&mut t.cuts, t.metrics.speech_start, t.metrics.speech_end);
            }
        }
        if !dir.join("final.wav").is_file() {
            p.final_file = None;
        }
        p.final_srt = Some(p.final_file.is_some() && p.final_srt != Some(false) && dir.join("final.srt").is_file());
        Ok(p)
    }

    pub fn open(dir: &Path) -> Result<Self> {
        let mut p = Self::read(dir)?;
        p.phrases.iter_mut().for_each(crate::text::refresh_marks);
        for sub in ["takes", "trash", "raw"] {
            std::fs::create_dir_all(p.dir.join(sub))?;
        }
        Ok(p)
    }

    pub fn save(&self) -> Result<()> {
        write_atomic(&self.dir.join("project.json"), &serde_json::to_vec_pretty(self)?)
    }

    /// Publish metadata only after the new version is safely on disk.
    pub fn commit(&mut self, next: Self) -> Result<()> {
        next.save()?;
        *self = next;
        Ok(())
    }

    /// Stage only the exact takes being deleted on the same filesystem. A locked
    /// WAV or an unwritable project.json must not strand half an archive.
    fn commit_removing(&mut self, next: Self, files: &[PathBuf]) -> Result<()> {
        if files.is_empty() { return self.commit(next); }
        let staging = tempfile::Builder::new().prefix(".purge-").tempdir_in(&self.dir)?;
        let mut moved = Vec::new();
        let result = (|| {
            for path in files {
                if !path.try_exists()? { continue; }
                let info = path.symlink_metadata()?;
                ensure!(info.is_file() && path.parent().is_some_and(|p| !p.is_symlink()),
                    "Не вдалося перевірити файл дубля: {}", path.display());
                #[cfg(windows)]
                ensure!(!info.permissions().readonly(), "Дубль доступний лише для читання: {}", path.display());
                let name = path.file_name().ok_or_else(|| anyhow::anyhow!("Невідомий файл дубля"))?;
                let staged = staging.path().join(name);
                ensure!(!staged.try_exists()?, "Повторювана назва файлу дубля");
                std::fs::rename(path, &staged)?;
                moved.push((path, staged));
            }
            self.commit(next)
        })();
        if let Err(error) = result {
            let mut failed = false;
            for (original, staged) in moved.into_iter().rev() {
                if original.try_exists().unwrap_or(true) || std::fs::rename(staged, original).is_err() {
                    failed = true;
                }
            }
            if failed {
                let preserved = staging.keep();
                return Err(anyhow::anyhow!("{error}. Файли, які не вдалося повернути, збережено в {}", preserved.display()));
            }
            return Err(error);
        }
        staging.close()?;
        Ok(())
    }

    pub fn take_path(&self, t: &TakeMeta) -> PathBuf {
        self.dir.join(if t.good { "takes" } else { "trash" }).join(&t.file)
    }

    pub fn edit_take(&mut self, id: &str, edit: Option<ClipEdit>) -> Result<()> {
        let i = self.takes.iter().position(|t| t.id == id).ok_or_else(|| anyhow::anyhow!("Дубль не знайдено"))?;
        let t = &self.takes[i];
        if let Some(value) = edit {
            let reader = hound::WavReader::open(self.take_path(t))?;
            let seconds = reader.duration() as f32 / reader.spec().sample_rate.max(1) as f32;
            value.validate(seconds, &t.cuts)?;
        }
        if t.edit == edit { return Ok(()); }
        let mut next = self.clone();
        next.takes[i].edit = edit;
        if self.best_take(t.phrase).is_some_and(|best| best.id == id) {
            next.final_file = None;
            next.final_srt = None;
        }
        self.commit(next)
    }

    /// Move a take between takes/ and trash/ when its verdict changes.
    pub fn set_good(&mut self, id: &str, good: bool, forced: bool) -> Result<()> {
        let i = self.takes.iter().position(|t| t.id == id).ok_or_else(|| anyhow::anyhow!("Дубль не знайдено"))?;
        let from = self.take_path(&self.takes[i]);
        let mut next = self.clone();
        next.takes[i].good = good;
        next.takes[i].forced = good && forced;
        next.takes[i].missing = false;
        let to = next.take_path(&next.takes[i]);
        ensure!(from.symlink_metadata().is_ok_and(|m| m.is_file()), "Файл дубля відсутній");
        if from != to {
            ensure!(!to.exists(), "У цій папці вже є однойменний дубль");
            // Start the retention window when the user discards an old take.
            if !good {
                std::fs::OpenOptions::new().write(true).open(&from)?.set_modified(std::time::SystemTime::now())?;
            }
            std::fs::rename(&from, &to)?;
        }
        if good && forced {
            next.takes[i].previous_text = None;
            // one forced take per phrase
            let ph = self.takes[i].phrase;
            for (j, t) in next.takes.iter_mut().enumerate() {
                if j != i && t.phrase == ph {
                    t.forced = false;
                }
            }
        }
        next.final_file = None;
        if let Err(err) = self.commit(next) {
            if from != to {
                std::fs::rename(to, from)?;
            }
            return Err(err);
        }
        Ok(())
    }

    /// The take export uses for a phrase: forced, else the best good one.
    pub fn best_take(&self, phrase: usize) -> Option<&TakeMeta> {
        self.takes.iter().filter(|t| t.phrase == phrase && t.eligible())
            .max_by_key(|t| t.rank())
    }

    /// Index the whole script in one pass. The last equal score wins, just
    /// like best_take, even if an old file has more than one forced recording.
    pub fn best_takes(&self) -> Vec<Option<&TakeMeta>> {
        let mut best: Vec<Option<&TakeMeta>> = vec![None; self.phrases.len()];
        for t in self.takes.iter().filter(|t| t.eligible()) {
            let Some(slot) = best.get_mut(t.phrase) else { continue };
            if slot.is_none_or(|old| t.rank() >= old.rank()) {
                *slot = Some(t);
            }
        }
        best
    }

    /// Remove one take and its file for good.
    pub fn delete_take(&mut self, id: &str) -> Result<()> {
        if let Some(i) = self.takes.iter().position(|t| t.id == id) {
            let path = self.take_path(&self.takes[i]);
            let mut next = self.clone();
            if next.takes.remove(i).good {
                next.final_file = None;
            }
            self.commit_removing(next, &[path])?;
        }
        Ok(())
    }

    pub fn covered(&self) -> usize {
        self.takes.iter().filter(|t| t.eligible()).map(|t| t.phrase).collect::<std::collections::HashSet<_>>().len()
    }

    /// Next monotonic take ID for `phrase`, never colliding even after deletions.
    pub fn next_take_id(&self, phrase: usize, score: u32) -> String {
        // A phrase can move, but its recordings keep their original IDs and filenames.
        let prefix = format!("p{:03}-t", phrase + 1);
        let max_n = self
            .takes
            .iter()
            .chain(self.archived_phrases.iter().flat_map(|line| &line.takes))
            .filter_map(|t| t.id.strip_prefix(&prefix)?.parse::<u32>().ok())
            .max()
            .unwrap_or(0);
        // A crash between writing a WAV and committing metadata can leave a
        // perfectly usable file on disk. Keep it even if the score repeats.
        let mut n = u64::from(max_n) + 1;
        loop {
            let id = format!("{prefix}{n:02}");
            let file = format!("{id}-s{score}.wav");
            if !["takes", "trash"].iter().any(|d| self.dir.join(d).join(&file).exists())
                && !self.takes.iter().chain(self.archived_phrases.iter().flat_map(|line| &line.takes)).any(|t| t.id == id)
            {
                return id;
            }
            n += 1;
        }
    }

    fn rebuild_text(&mut self) {
        self.final_file = None;
        self.final_srt = None;
        self.text = self.phrases.iter().map(|p| p.text.as_str()).collect::<Vec<_>>().join(" ");
    }

    pub fn update_phrase(&mut self, idx: usize, text: &str, rate: f32) -> Result<()> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Err(anyhow::anyhow!("текст фрази не може бути порожнім"));
        }
        if idx >= self.phrases.len() {
            return Err(anyhow::anyhow!("фразу не знайдено"));
        }
        let phrase = crate::text::phrase_from_text(trimmed, idx, rate);
        ensure!(!phrase.words.is_empty(), "Фраза має містити слова");
        let mut next = self.clone();
        for t in next.takes.iter_mut().filter(|t| t.phrase == idx) {
            let original = t.previous_text.as_deref().unwrap_or(&self.phrases[idx].text);
            let same = original.split_whitespace().map(crate::text::normalize).filter(|s| !s.is_empty())
                .eq(trimmed.split_whitespace().map(crate::text::normalize).filter(|s| !s.is_empty()));
            t.previous_text = (!same).then(|| original.to_owned());
            if !same {
                t.forced = false;
            }
        }
        next.phrases[idx] = phrase;
        next.rebuild_text();
        self.commit(next)
    }

    pub fn insert_phrase(&mut self, after_idx: usize, text: &str, rate: f32) -> Result<usize> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Err(anyhow::anyhow!("текст фрази не може бути порожнім"));
        }
        ensure!(after_idx < self.phrases.len(), "Фразу не знайдено");
        let pos = after_idx + 1;
        let phrase = crate::text::phrase_from_text(trimmed, pos, rate);
        ensure!(!phrase.words.is_empty(), "Фраза має містити слова");
        let mut next = self.clone();
        for entry in &mut next.archived_phrases {
            if entry.at >= pos { entry.at += 1; }
        }
        next.phrases.insert(pos, phrase);
        for (i, p) in next.phrases.iter_mut().enumerate() {
            p.idx = i;
        }
        for t in &mut next.takes {
            if t.phrase >= pos {
                t.phrase += 1;
            }
        }
        next.rebuild_text();
        self.commit(next)?;
        Ok(pos)
    }

    pub fn archive_phrase(&mut self, idx: usize) -> Result<()> {
        ensure!(self.phrases.len() > 1, "У проєкті має залишитись хоча б одна фраза");
        ensure!(idx < self.phrases.len(), "Фразу не знайдено");
        let mut next = self.clone();
        let text = next.phrases.remove(idx).text;
        let takes = next.takes.extract_if(.., |t| t.phrase == idx).collect();
        for t in &mut next.takes {
            if t.phrase > idx { t.phrase -= 1; }
        }
        for (i, p) in next.phrases.iter_mut().enumerate() { p.idx = i; }
        let slot = next.archived_phrases.partition_point(|entry| entry.at <= idx);
        for entry in &mut next.archived_phrases[slot..] { entry.at -= 1; }
        let mut stamp = chrono::Utc::now().timestamp_micros();
        while next.archived_phrases.iter().any(|a| a.id == stamp.to_string()) { stamp += 1; }
        next.archived_phrases.insert(slot, ArchivedPhrase { id: stamp.to_string(), at: idx, text, takes });
        next.rebuild_text();
        self.commit(next)
    }

    pub fn restore_phrase(&mut self, id: &str, rate: f32) -> Result<usize> {
        let slot = self.archived_phrases.iter().position(|a| a.id == id).ok_or_else(|| anyhow::anyhow!("Фразу не знайдено в архіві"))?;
        let mut next = self.clone();
        let entry = next.archived_phrases.remove(slot);
        let pos = entry.at;
        let phrase = crate::text::phrase_from_text(&entry.text, pos, rate);
        ensure!(pos <= next.phrases.len() && !phrase.words.is_empty(), "Не вдалося відновити фразу");
        for archived in &mut next.archived_phrases[slot..] { archived.at += 1; }
        next.phrases.insert(pos, phrase);
        for (i, p) in next.phrases.iter_mut().enumerate() { p.idx = i; }
        for t in &mut next.takes {
            if t.phrase >= pos { t.phrase += 1; }
        }
        for mut take in entry.takes {
            take.phrase = pos;
            let path = self.take_path(&take);
            take.missing = !path.symlink_metadata().is_ok_and(|m| m.is_file());
            if !take.missing && !take.good {
                std::fs::OpenOptions::new().write(true).open(path)?.set_modified(std::time::SystemTime::now())?;
            }
            next.takes.push(take);
        }
        next.rebuild_text();
        self.commit(next)?;
        Ok(pos)
    }

    pub fn purge_phrase(&mut self, id: &str) -> Result<()> {
        let slot = self.archived_phrases.iter().position(|a| a.id == id).ok_or_else(|| anyhow::anyhow!("Фразу не знайдено в архіві"))?;
        let mut next = self.clone();
        let line = next.archived_phrases.remove(slot);
        let paths: Vec<_> = line.takes.iter().map(|t| self.take_path(t)).collect();
        self.commit_removing(next, &paths)
    }

    pub fn recalc_timing(&mut self, rate: f32) {
        let rate = rate.max(1.0);
        for p in &mut self.phrases {
            p.est_sec = p.syllables as f32 / rate;
        }
    }

    pub fn empty_trash(&mut self) -> Result<usize> {
        let mut next = self.clone();
        let files: Vec<_> = self.takes.iter().filter(|t| !t.good).map(|t| self.take_path(t)).collect();
        next.takes.retain(|t| t.good);
        if !files.is_empty() { self.commit_removing(next, &files)?; }
        Ok(files.len())
    }

    pub fn rename(&mut self, name: &str) -> Result<()> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(anyhow::anyhow!("назва не може бути порожньою"));
        }
        let mut next = self.clone();
        next.name = trimmed.to_string();
        self.commit(next)
    }

    pub fn summary(&self) -> ProjectSummary {
        let mut covered = 0;
        let mut sum = 0u64;
        let mut scored = 0;
        for t in self.best_takes().into_iter().flatten() {
            covered += 1;
            if t.recovered.is_none() {
                sum += u64::from(t.verdict.score);
                scored += 1;
            }
        }
        let avg_score = (scored != 0).then(|| (sum as f64 / scored as f64).round() as u32);
        let updated = std::fs::metadata(self.dir.join("project.json")).and_then(|m| m.modified()).ok()
            .map(|t| chrono::DateTime::<chrono::Utc>::from(t).timestamp_millis())
            .or_else(|| chrono::DateTime::parse_from_rfc3339(&self.created).ok().map(|t| t.timestamp_millis()));
        ProjectSummary {
            name: self.name.clone(),
            dir: self.dir.clone(),
            phrases: self.phrases.len(),
            covered,
            created: self.created.clone(),
            updated,
            has_final: self.final_file.is_some(),
            style_id: self.style_id.clone(),
            language: self.language.clone(),
            takes_count: self.takes.len(),
            avg_score,
        }
    }
}

pub fn list(root: &Path) -> Vec<ProjectSummary> {
    let mut out: Vec<ProjectSummary> = std::fs::read_dir(root)
        .map(|rd| rd.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir()) && e.file_name() != ARCHIVE)
            .filter_map(|e| Project::read(&e.path()).ok()).map(|p| p.summary()).collect())
        .unwrap_or_default();
    out.sort_by(|a, b| b.updated.cmp(&a.updated).then_with(|| a.name.cmp(&b.name)));
    out
}

// Only names produced by VoxTake 1 and 2, never a user's session-*.wav.
pub(crate) fn session_filename(name: &str) -> bool {
    let Some(stamp) = name.strip_prefix("session-").and_then(|s| s.strip_suffix(".wav")) else { return false };
    let digits = |s: &str, len| s.len() == len && s.bytes().all(|c| c.is_ascii_digit());
    let mut parts = stamp.split('-');
    digits(parts.next().unwrap_or_default(), 8)
        && digits(parts.next().unwrap_or_default(), 6)
        && parts.next().is_none_or(|s| digits(s, 9))
        && parts.next().is_none()
}

/// Delete trashed takes and raw session copies older than `days` in every project.
pub fn clean_trash(root: &Path, days: u32) {
    if days == 0 { return; }
    let limit = std::time::Duration::from_secs(days as u64 * 86_400);
    let Ok(rd) = std::fs::read_dir(root) else { return };
    for e in rd.flatten() {
        let dir = e.path();
        if e.file_name() == ARCHIVE || dir.is_symlink() || !dir.join("project.json").is_file() {
            continue;
        }
        let Ok(mut p) = Project::read(&dir) else { continue };
        let trashed: std::collections::HashSet<_> = p.takes.iter()
            .filter(|t| !t.good).map(|t| t.file.as_str()).collect();
        let mut removed = std::collections::HashSet::new();
        for sub in ["trash", "raw"] {
            if dir.join(sub).is_symlink() {
                continue;
            }
            let Ok(files) = std::fs::read_dir(dir.join(sub)) else { continue };
            for f in files.flatten() {
                if !f.file_type().is_ok_and(|t| t.is_file()) { continue; }
                let name = f.file_name();
                let name = name.to_string_lossy();
                let ours = if sub == "raw" {
                    session_filename(&name)
                } else {
                    trashed.contains(name.as_ref())
                };
                if !ours { continue; }
                let old = f.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).map(|age| age > limit).unwrap_or(false);
                if old {
                    if sub == "trash" { removed.insert(name.into_owned()); }
                    else { let _ = std::fs::remove_file(f.path()); }
                }
            }
        }
        // Make a single metadata update per project, with rollback on failure.
        if !removed.is_empty() {
            let mut next = p.clone();
            next.takes.retain(|t| t.good || !removed.contains(&t.file));
            let files: Vec<_> = removed.iter().map(|name| dir.join("trash").join(name)).collect();
            let _ = p.commit_removing(next, &files);
        }
    }
}

const ARCHIVE: &str = ".voxtake-archive";

fn archive_dir(root: &Path) -> Result<PathBuf> {
    let path = root.join(ARCHIVE);
    if path.try_exists()? || path.is_symlink() {
        ensure!(path.is_dir() && !path.is_symlink() && path.canonicalize()?.parent() == Some(root.canonicalize()?.as_path())
            && !path.join("project.json").exists(), "Замість архіву знайдено сторонній файл, посилання або проєкт");
    }
    Ok(path)
}

pub fn archived(root: &Path) -> Result<Vec<ProjectSummary>> {
    Ok(list(&archive_dir(root)?))
}

fn checked_project(parent: &Path, dir: &Path) -> Result<PathBuf> {
    ensure!(!dir.is_symlink() && !dir.join("project.json").is_symlink(), "Неможливо перемістити посилання");
    let actual = dir.canonicalize()?;
    ensure!(actual.parent() == Some(parent.canonicalize()?.as_path()) && Project::read(&actual).is_ok(),
        "Не знайдено проєкт VoxTake у вибраній папці");
    Ok(actual)
}

/// Move the complete folder, including originals and export. No project files
/// are rewritten. A newer project with the same name is never replaced.
pub fn move_project(root: &Path, dir: &Path, restore: bool) -> Result<PathBuf> {
    let archive = archive_dir(root)?;
    let (from, to) = if restore { (archive.as_path(), root) } else { (root, archive.as_path()) };
    let source = checked_project(from, dir)?;
    if !restore && !archive.try_exists()? {
        std::fs::create_dir(&archive)?;
    }
    let name = source.file_name().ok_or_else(|| anyhow::anyhow!("Невідома назва папки"))?;
    let mut target = to.join(name);
    let mut n = 2;
    while target.try_exists()? || target.is_symlink() {
        target = to.join(format!("{} {n}", name.to_string_lossy()));
        n += 1;
    }
    std::fs::rename(source, &target)?;
    Ok(target)
}

/// Permanent deletion is only offered for projects already in the archive.
pub fn delete_project(root: &Path, dir: &Path) -> Result<()> {
    let archived = checked_project(&archive_dir(root)?, dir)?;
    std::fs::remove_dir_all(archived)?;
    Ok(())
}

/// A 16-bit mono WAV in memory, for playback in the UI.
pub fn wav_bytes(x: &[f32], sr: u32) -> Result<Vec<u8>> {
    let mut cur = std::io::Cursor::new(Vec::with_capacity(x.len() * 2 + 44));
    {
        let spec = hound::WavSpec { channels: 1, sample_rate: sr, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
        let mut w = hound::WavWriter::new(&mut cur, spec)?;
        for s in x {
            w.write_sample((s.clamp(-1.0, 1.0) * 32767.0) as i16)?;
        }
        w.finalize()?;
    }
    Ok(cur.into_inner())
}

pub fn write_wav(path: &Path, x: &[f32], sr: u32) -> Result<()> {
    let tmp = prepare_wav(path, x, sr)?;
    tmp.persist_noclobber(path)?;
    Ok(())
}

pub fn prepare_wav(path: &Path, x: &[f32], sr: u32) -> Result<tempfile::NamedTempFile> {
    prepare_wav_with_progress(path, x, sr, |_| Ok(()))
}

pub fn prepare_wav_with_progress(path: &Path, x: &[f32], sr: u32, mut progress: impl FnMut(f32) -> Result<()>) -> Result<tempfile::NamedTempFile> {
    ensure!(sr > 0 && !x.is_empty(), "Немає звуку для збереження");
    ensure!(x.len() <= (u32::MAX as usize - 128) / 3, "Запис перевищує розмір стандартного WAV. Розділи його на частини");
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap_or_else(|| Path::new(".")))?;
    let spec = hound::WavSpec { channels: 1, sample_rate: sr, bits_per_sample: 24, sample_format: hound::SampleFormat::Int };
    let mut w = hound::WavWriter::new(std::io::BufWriter::new(tmp.as_file_mut()), spec)?;
    for (i, chunk) in x.chunks(262_144).enumerate() {
        progress((i * 262_144) as f32 / x.len() as f32)?;
        for s in chunk {
            w.write_sample((s.clamp(-1.0, 1.0) * 8_388_607.0) as i32)?;
        }
    }
    w.finalize()?;
    tmp.as_file().sync_all()?;
    Ok(tmp)
}

pub fn read_wav(path: &Path) -> Result<(Vec<f32>, u32)> {
    let mut r = hound::WavReader::open(path)?;
    let spec = r.spec();
    let ch = spec.channels as usize;
    ensure!(ch > 0 && spec.sample_rate > 0 && (1..=32).contains(&spec.bits_per_sample), "Пошкоджено заголовок WAV");
    let data: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => r.samples::<f32>().collect::<Result<_, _>>()?,
        hound::SampleFormat::Int => {
            let scale = (1i64 << (spec.bits_per_sample - 1)) as f32;
            r.samples::<i32>().map(|s| s.map(|v| v as f32 / scale)).collect::<Result<_, _>>()?
        }
    };
    let mono = if ch == 1 { data } else { data.chunks(ch).map(|c| c.iter().sum::<f32>() / ch as f32).collect() };
    Ok((mono, spec.sample_rate))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_take(id: &str, phrase: usize, good: bool, score: u32) -> TakeMeta {
        TakeMeta {
            id: id.into(),
            phrase,
            file: format!("{id}.wav"),
            good,
            missing: false,
            previous_text: None,
            edit: None,
            origin: None,
            recovered: None,
            forced: false,
            verdict: Verdict { score, good, reasons: vec![], parts: Default::default() },
            metrics: Metrics::default(),
            cuts: vec![],
            heard: String::new(),
            created: String::new(),
        }
    }

    #[test]
    fn clip_edit_changes_preview_and_export_without_touching_source() {
        let dir = tempfile::tempdir().unwrap();
        let phrases = crate::text::phrases_from_texts(&["Мова.".into()], 5.);
        let mut p = Project::create(dir.path(), "Edits", "Мова.".into(), "s".into(), "uk".into(), phrases).unwrap();
        let mut t = mk_take("p001-t01", 0, true, 92);
        t.cuts = vec![(0.25, 0.4), (0.32, 0.5)];
        t.metrics.speech_start = 0.11;
        t.metrics.speech_end = 0.88;
        let path = p.take_path(&t);
        write_wav(&path, &[0.0; 16_000], 16_000).unwrap();
        let original = std::fs::read(&path).unwrap();
        p.takes.push(t.clone());
        p.final_file = Some("final.wav".to_string());
        let rendering = |p: &Project| crate::export::render_take(p, &p.takes[0]).unwrap().0.len();
        let initial = rendering(&p);
        let edit = ClipEdit { start: 0.2, end: 0.8, cut_repeats: false };
        p.edit_take(&t.id, Some(edit)).unwrap();
        assert!(p.final_file.is_none());
        let mut p = Project::open(&p.dir).unwrap();
        assert_eq!(p.takes[0].edit, Some(edit));
        assert_eq!(rendering(&p), 9600);
        for invalid in [
            ClipEdit { start: 0.9, ..edit }, ClipEdit { start: -0.01, ..edit },
            ClipEdit { end: 1.1, ..edit }, ClipEdit { start: f32::NAN, ..edit },
            ClipEdit { start: 0.26, end: 0.45, cut_repeats: true },
        ] {
            assert!(p.edit_take(&t.id, Some(invalid)).is_err());
            assert_eq!(p.takes[0].edit, Some(edit));
        }
        p.edit_take(&t.id, Some(ClipEdit { cut_repeats: true, ..edit })).unwrap();
        assert_eq!(rendering(&p), 9600 - 4000 - 128);
        p.edit_take(&t.id, None).unwrap();
        assert_eq!(rendering(&p), initial);
        assert_eq!(original, std::fs::read(&path).unwrap());
    }

    #[test]
    fn recent_projects_follow_edits_and_selection_matches_export() {
        let dir = tempfile::tempdir().unwrap();
        let text = "Один. Два. Три.";
        let create = |name| {
            let phrases = crate::text::phrases_from_texts(&["Один.".into(), "Два.".into(), "Три.".into()], 5.);
            Project::create(dir.path(), name, text.into(), "s".into(), "uk".into(), phrases).unwrap()
        };
        let mut p = create("First");
        let old = create("Second");
        let past = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
        std::fs::OpenOptions::new().write(true).open(old.dir.join("project.json")).unwrap().set_modified(past).unwrap();
        for (i, (phrase, score, chosen)) in [(0, 94, false), (0, 94, false), (2, 98, false), (2, 88, true)].into_iter().enumerate() {
            let mut t = mk_take(&format!("t{i}"), phrase, true, score);
            t.forced = chosen;
            std::fs::write(p.take_path(&t), []).unwrap();
            p.takes.push(t);
        }
        p.save().unwrap();
        let selection = p.best_takes();
        assert_eq!(selection[0].unwrap().id, "t1");
        assert!(selection[1].is_none());
        assert_eq!(selection[2].unwrap().id, "t3");
        for (i, t) in selection.iter().enumerate() {
            assert_eq!(t.map(|x| &x.id), p.best_take(i).map(|x| &x.id));
        }
        let recent = list(dir.path());
        assert_eq!(recent[0].dir, p.dir);
        assert!(recent[0].updated > recent[1].updated);
        assert_eq!(recent[0].covered, 2);
        assert_eq!(recent[0].avg_score, Some(91));
    }

    #[test]
    fn rewritten_lines_need_review_and_missing_files_are_excluded() {
        let dir = tempfile::tempdir().unwrap();
        let text = "Місто спить.";
        let phrases = crate::text::phrases_from_texts(&[text.into()], 5.);
        let mut p = Project::create(dir.path(), "Review", text.into(), "s".into(), "uk".into(), phrases).unwrap();
        let t = mk_take("p001-t01", 0, true, 97);
        std::fs::write(p.take_path(&t), []).unwrap();
        p.takes.push(t.clone());
        p.update_phrase(0, "МІСТО, спить!", 5.).unwrap();
        assert_eq!(p.covered(), 1);
        p.update_phrase(0, "Місто прокидається.", 5.).unwrap();
        assert!(p.best_take(0).is_none());
        assert_eq!(list(dir.path())[0].covered, 0);
        let mut p = Project::open(&p.dir).unwrap();
        assert!(p.takes[0].previous_text.is_some() && p.take_path(&t).exists());
        p.update_phrase(0, text, 5.).unwrap();
        assert_eq!(p.covered(), 1);
        p.update_phrase(0, "Місто живе.", 5.).unwrap();
        p.set_good(&t.id, true, true).unwrap();
        assert!(p.best_take(0).unwrap().forced);
        std::fs::remove_file(p.take_path(&t)).unwrap();
        let p = Project::open(&p.dir).unwrap();
        assert_eq!(p.covered(), 0);
        assert!(p.takes[0].missing);
        std::fs::write(p.take_path(&t), []).unwrap();
        assert_eq!(Project::open(&p.dir).unwrap().covered(), 1);
    }

    #[test]
    fn trash_retention_starts_when_the_old_recording_is_discarded() {
        let dir = tempfile::tempdir().unwrap();
        let phrases = crate::text::phrases_from_texts(&["Слова.".into()], 5.);
        let mut p = Project::create(dir.path(), "Trash", "Слова.".into(), "s".into(), "uk".into(), phrases).unwrap();
        let t = mk_take("p001-t01", 0, true, 80);
        let past = std::time::SystemTime::now() - std::time::Duration::from_secs(30 * 86_400);
        std::fs::File::create(p.take_path(&t)).unwrap().set_modified(past).unwrap();
        p.takes.push(t.clone());
        p.set_good(&t.id, false, false).unwrap();
        clean_trash(dir.path(), 7);
        assert!(p.take_path(&p.takes[0]).exists());
    }

    #[test]
    fn next_take_id_does_not_collide_after_delete() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let phrases = crate::text::phrases_from_texts(&["Перша.".into(), "Друга.".into()], 5.0);
        let mut p = Project::create(dir, "test", "Перша. Друга.".into(), "dammer-true-crime".into(), "uk".into(), phrases).unwrap();
        p.takes.push(mk_take("p001-t01", 0, false, 40));
        p.takes.push(mk_take("p001-t02", 0, true, 85));
        p.delete_take("p001-t01").unwrap();
        assert_eq!(p.next_take_id(0, 85), "p001-t03");
        std::fs::write(p.dir.join("takes/p001-t03-s85.wav"), b"keep").unwrap();
        assert_eq!(p.next_take_id(0, 85), "p001-t04");
    }

    #[test]
    fn archived_lines_survive_reopening_and_restore_in_either_order() {
        let dir = tempfile::tempdir().unwrap();
        let lines = ["Альфа.", "Бета.", "Гамма.", "Дельта."].map(str::to_owned);
        for reverse in [false, true] {
            let mut p = Project::create(dir.path(), "Проба", lines.join(" "), "natural-voice".into(), "uk".into(),
                crate::text::phrases_from_texts(&lines, 5.)).unwrap();
            let mut take = mk_take("p002-t01", 1, true, 92);
            take.forced = true;
            take.edit = Some(ClipEdit { start: 0.1, end: 0.6, cut_repeats: false });
            let rejected = mk_take("p003-t01", 2, false, 40);
            let bad_file = p.take_path(&rejected);
            let good_file = p.take_path(&take);
            std::fs::write(&good_file, b"preserve").unwrap();
            std::fs::write(&bad_file, b"retry").unwrap();
            let past = std::time::SystemTime::now() - std::time::Duration::from_secs(30 * 86_400);
            std::fs::OpenOptions::new().write(true).open(&bad_file).unwrap().set_modified(past).unwrap();
            p.takes.extend([take, rejected]);
            p.final_file = Some("final.wav".into());
            p.archive_phrase(2).unwrap();
            p.archive_phrase(1).unwrap();
            assert_eq!(p.text, "Альфа. Дельта.");
            assert!(p.final_file.is_none() && p.takes.is_empty());
            assert_eq!(p.next_take_id(1, 80), "p002-t02");
            assert_eq!(p.next_take_id(2, 80), "p003-t02");
            p.insert_phrase(0, "Вставка.", 5.).unwrap();
            clean_trash(dir.path(), 7);
            let mut p = Project::open(&p.dir).unwrap();
            assert_eq!(p.empty_trash().unwrap(), 0);
            assert_eq!(p.archived_phrases.len(), 2);
            let mut ids: Vec<_> = p.archived_phrases.iter().map(|r| r.id.clone()).collect();
            if reverse { ids.reverse(); }
            for id in ids {
                p.restore_phrase(&id, 6.).unwrap();
                assert!(p.restore_phrase(&id, 6.).is_err());
            }
            assert_eq!(p.text, "Альфа. Вставка. Бета. Гамма. Дельта.");
            assert!(p.archived_phrases.is_empty());
            let best = p.best_take(2).unwrap();
            assert!(best.forced && best.edit.unwrap().start == 0.1);
            assert_eq!(p.takes.iter().find(|t| !t.good).unwrap().phrase, 3);
            clean_trash(dir.path(), 7);
            assert_eq!(std::fs::read(good_file).unwrap(), b"preserve");
            assert_eq!(std::fs::read(bad_file).unwrap(), b"retry");
            assert_eq!(Project::open(&p.dir).unwrap().covered(), 1);
        }
    }

    #[test]
    fn only_a_specific_archived_line_can_be_purged() {
        let dir = tempfile::tempdir().unwrap();
        let lines = ["Перший.", "Другий.", "Третій."].map(str::to_owned);
        let mut p = Project::create(dir.path(), "Тест", lines.join(" "), "natural-voice".into(), "uk".into(),
            crate::text::phrases_from_texts(&lines, 5.)).unwrap();
        for i in 0..3 {
            let take = mk_take(&format!("t{i}"), i, true, 85);
            std::fs::write(p.take_path(&take), b"saved").unwrap();
            p.takes.push(take);
        }
        p.archive_phrase(0).unwrap();
        p.archive_phrase(1).unwrap();
        assert!(p.archive_phrase(0).is_err());
        assert!(p.purge_phrase("unknown").is_err());
        let id = p.archived_phrases[0].id.clone();
        p.purge_phrase(&id).unwrap();
        assert!(!p.dir.join("takes/t0.wav").exists());
        assert!(p.dir.join("takes/t1.wav").is_file() && p.dir.join("takes/t2.wav").is_file());
        let mut p = Project::open(&p.dir).unwrap();
        assert_eq!(p.archived_phrases.len(), 1);
        let id = p.archived_phrases[0].id.clone();
        assert_eq!(p.restore_phrase(&id, 5.).unwrap(), 1);
        assert_eq!(p.text, "Другий. Третій.");
        assert_eq!(p.covered(), 2);
    }

    #[test]
    fn phrase_crud_updates_take_indices() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let phrases = crate::text::phrases_from_texts(&["Перша.".into(), "Друга.".into()], 5.0);
        let mut p = Project::create(dir, "test", "Перша. Друга.".into(), "dammer-true-crime".into(), "uk".into(), phrases).unwrap();
        p.takes.push(mk_take("p002-t01", 1, true, 90));
        let pos = p.insert_phrase(0, "Вставка.", 5.0).unwrap();
        assert_eq!(pos, 1);
        assert_eq!(p.phrases.len(), 3);
        assert_eq!(p.takes[0].phrase, 2);
        assert_eq!(p.next_take_id(1, 85), "p002-t02", "IDs remain unique after insertion");
        p.update_phrase(1, "Оновлена вставка.", 5.0).unwrap();
        assert_eq!(p.phrases[1].text, "Оновлена вставка.");
        p.archive_phrase(1).unwrap();
        assert_eq!(p.phrases.len(), 2);
        assert_eq!(p.takes[0].phrase, 1);
    }

    #[test]
    fn failed_trash_cleanup_rolls_back_files_and_metadata() {
        let root = tempfile::tempdir().unwrap();
        let mut p = Project::create(root.path(), "Проба", "Раз.".into(), "natural-voice".into(), "uk".into(),
            crate::text::split("Раз.", 5., 1., 8.)).unwrap();
        p.takes = vec![mk_take("a", 0, false, 1), mk_take("b", 0, false, 2)];
        p.save().unwrap();
        let first = p.take_path(&p.takes[0]);
        let second = p.take_path(&p.takes[1]);
        std::fs::write(&first, b"one").unwrap();
        std::fs::create_dir(&second).unwrap();
        assert!(p.empty_trash().is_err());
        assert_eq!(std::fs::read(&first).unwrap(), b"one");
        assert_eq!(Project::open(&p.dir).unwrap().takes.len(), 2);
        std::fs::remove_dir(&second).unwrap();
        std::fs::write(&second, b"two").unwrap();
        let json = p.dir.join("project.json");
        std::fs::rename(&json, p.dir.join("original.json")).unwrap();
        std::fs::create_dir(&json).unwrap();
        assert!(p.empty_trash().is_err());
        assert_eq!(p.takes.len(), 2);
        assert_eq!(std::fs::read(&first).unwrap(), b"one");
        assert_eq!(std::fs::read(&second).unwrap(), b"two");
    }

    #[test]
    fn empty_trash_removes_only_bad_takes() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let phrases = crate::text::phrases_from_texts(&["Перша.".into()], 5.0);
        let mut p = Project::create(dir, "test", "Перша.".into(), "dammer-true-crime".into(), "uk".into(), phrases).unwrap();
        let good = mk_take("p001-t01", 0, true, 90);
        let bad = mk_take("p001-t02", 0, false, 30);
        std::fs::write(p.take_path(&good), b"ok").unwrap();
        std::fs::write(p.take_path(&bad), b"bad").unwrap();
        p.takes.push(good.clone());
        p.takes.push(bad.clone());
        let removed = p.empty_trash().unwrap();
        assert_eq!(removed, 1);
        assert_eq!(p.takes.len(), 1);
        assert!(p.take_path(&good).exists());
        assert!(!p.take_path(&bad).exists());
    }

    #[test]
    fn failed_move_does_not_change_take_or_overwrite_destination() {
        let dir = tempfile::tempdir().unwrap();
        let phrases = crate::text::split("Спроба.", 5., 1., 8.);
        let mut p = Project::create(dir.path(), "AUX", "Спроба.".into(), "test".into(), "uk".into(), phrases).unwrap();
        let t = mk_take("p001-t01", 0, true, 80);
        std::fs::write(p.take_path(&t), b"one").unwrap();
        let conflict = p.dir.join("trash").join(&t.file);
        std::fs::write(&conflict, b"two").unwrap();
        p.takes.push(t.clone());
        p.save().unwrap();
        assert!(p.set_good(&t.id, false, false).is_err());
        assert!(p.takes[0].good);
        assert_eq!(std::fs::read(conflict).unwrap(), b"two");
        assert_eq!(std::fs::read(p.take_path(&t)).unwrap(), b"one");
        assert!(Project::open(&p.dir).unwrap().takes[0].good);
    }

    #[test]
    fn archive_survives_cleanup_and_restores_without_overwriting_namesakes() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let make = || Project::create(root, "Запис", "Текст.".into(), "s".into(), "uk".into(),
            crate::text::split("Текст.", 5., 1., 8.)).unwrap();
        let original = make();
        let session = Path::new("raw").join("session-20240101-123456.wav");
        let past = std::time::SystemTime::now() - std::time::Duration::from_secs(30 * 86_400);
        std::fs::File::create(original.dir.join(&session)).unwrap().set_modified(past).unwrap();
        assert!(delete_project(root, &original.dir).is_err());
        assert!(archived(root).unwrap().is_empty());
        let archived_dir = move_project(root, &original.dir, false).unwrap();
        assert!(list(root).is_empty());
        assert_eq!(archived(root).unwrap()[0].dir, archived_dir);
        clean_trash(root, 1);
        let replacement = make();
        let restored = move_project(root, &archived_dir, true).unwrap();
        assert_ne!(replacement.dir, restored);
        assert_eq!(list(root).len(), 2);
        assert_eq!(Project::open(&restored).unwrap().dir, restored);
        assert!(restored.join(&session).is_file());
        let archived_dir = move_project(root, &restored, false).unwrap();
        delete_project(root, &archived_dir).unwrap();
        assert!(archived(root).unwrap().is_empty());
        assert_eq!(list(root)[0].dir, replacement.dir);
        let other = tempfile::tempdir().unwrap();
        assert!(move_project(other.path(), &replacement.dir, false).is_err());
        assert!(replacement.dir.exists());
    }

    #[test]
    fn cleanup_preserves_unrelated_files() {
        let dir = tempfile::tempdir().unwrap();
        let ph = crate::text::split("Привіт!", 5., 1., 8.);
        let p = Project::create(dir.path(), "Test", "Привіт!".into(), "test".into(), "uk".into(), ph).unwrap();
        let raw = p.dir.join("raw").join("session-important.wav");
        let note = p.dir.join("trash").join("notes.txt");
        let session = p.dir.join("raw").join("session-20200101-112233-000000000.wav");
        std::fs::write(&raw, b"raw").unwrap();
        std::fs::write(&note, b"notes").unwrap();
        let past = std::time::SystemTime::now() - std::time::Duration::from_secs(30 * 86_400);
        std::fs::write(&session, b"sample").unwrap();
        for path in [&session, &raw, &note] {
            std::fs::OpenOptions::new().write(true).open(path).unwrap().set_modified(past).unwrap();
        }
        clean_trash(dir.path(), 0);
        assert!(session.exists());
        clean_trash(dir.path(), 7);
        assert!(!session.exists());
        assert!(raw.exists() && note.exists());
    }

    #[test]
    fn bad_edits_leave_disk_and_memory_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let ph = crate::text::split("Привіт!", 5., 1., 8.);
        let mut p = Project::create(dir.path(), "Test", "Привіт!".into(), "test".into(), "uk".into(), ph).unwrap();
        assert!(p.update_phrase(0, "...", 5.).is_err());
        assert!(p.insert_phrase(0, "—", 5.).is_err());
        assert!(p.insert_phrase(usize::MAX, "Після.", 5.).is_err());
        assert_eq!(p.text, "Привіт!");
        assert_eq!(Project::open(&p.dir).unwrap().text, p.text);
    }
}
