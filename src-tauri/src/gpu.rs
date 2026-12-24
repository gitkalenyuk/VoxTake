//! GPU acceleration: detect the machine, choose a backend, install what it needs.
//!
//! Windows + NVIDIA: our own `voxtake-gpu-cuda.exe` (shipped with the app) plus the CUDA
//! runtime DLLs, downloaded from NVIDIA's official redistributable server and checked by SHA-256.
//! macOS: Metal is built into the app; nothing to install.
//! AMD / Intel on Windows: Vulkan worker (needs a Vulkan build of the worker), else CPU.

use anyhow::{Context, Result, anyhow};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Serialize)]
pub struct Gpu {
    pub name: String,
    pub vendor: String,
    pub vram_mb: Option<u64>,
    pub driver: Option<String>,
    /// highest CUDA version the driver supports
    pub cuda: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Hardware {
    pub os: String,
    pub arch: String,
    pub cpu: String,
    pub threads: usize,
    pub ram_gb: Option<u64>,
    pub gpus: Vec<Gpu>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Plan {
    /// "cuda" | "vulkan" | "metal" | "cpu"
    pub backend: String,
    pub title: String,
    pub detail: String,
    pub download_mb: u64,
    /// the worker program for this backend is present
    pub worker_found: bool,
    /// runtime files are in place (or none are needed)
    pub installed: bool,
    /// can be installed by the button
    pub installable: bool,
    pub recommended_model: String,
    pub action_url: Option<String>,
}

pub const CUDA_REDIST: &str = "https://developer.download.nvidia.com/compute/cuda/redist/redistrib_12.9.1.json";
const CUDA_DLLS: &[&str] = &["cudart64_12.dll", "cublas64_12.dll", "cublasLt64_12.dll"];

pub fn gpu_dir() -> PathBuf {
    crate::settings::data_dir().join("gpu")
}

pub fn cuda_dir() -> PathBuf {
    gpu_dir().join("cuda12")
}

fn quiet(cmd: &str) -> Command {
    let mut c = Command::new(cmd);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    c
}

fn run(cmd: &str, args: &[&str]) -> Option<String> {
    let out = quiet(cmd).args(args).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).to_string())
}

fn vendor_of(name: &str) -> String {
    let n = name.to_lowercase();
    if n.contains("nvidia") || n.contains("geforce") || n.contains("rtx") || n.contains("quadro") {
        "nvidia"
    } else if n.contains("amd") || n.contains("radeon") {
        "amd"
    } else if n.contains("intel") || n.contains("arc") {
        "intel"
    } else if n.contains("apple") {
        "apple"
    } else {
        "other"
    }
    .into()
}

pub fn detect() -> Hardware {
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
    let mut hw = Hardware { os: std::env::consts::OS.into(), arch: std::env::consts::ARCH.into(), cpu: String::new(), threads, ram_gb: None, gpus: vec![] };

    // NVIDIA: nvidia-smi knows the driver and its CUDA level
    if let Some(csv) = run("nvidia-smi", &["--query-gpu=name,memory.total,driver_version", "--format=csv,noheader,nounits"]) {
        let cuda = run("nvidia-smi", &[]).and_then(|t| {
            t.split("CUDA").skip(1).find_map(|part| part.split(':').nth(1)).map(|v| v.split_whitespace().next().unwrap_or("").trim_end_matches('|').to_string())
        });
        for line in csv.lines().filter(|l| !l.trim().is_empty()) {
            let f: Vec<&str> = line.split(',').map(|x| x.trim()).collect();
            hw.gpus.push(Gpu {
                name: f.first().unwrap_or(&"NVIDIA").to_string(),
                vendor: "nvidia".into(),
                vram_mb: f.get(1).and_then(|x| x.parse().ok()),
                driver: f.get(2).map(|x| x.to_string()),
                cuda: cuda.clone(),
            });
        }
    }

    #[cfg(windows)]
    {
        let query = r#"
            [Console]::OutputEncoding = [System.Text.Encoding]::UTF8
            $cpu = Get-ItemPropertyValue -Path 'HKLM:\HARDWARE\DESCRIPTION\System\CentralProcessor\0' -Name ProcessorNameString -ErrorAction SilentlyContinue
            if ($cpu) { Write-Output ('cpu|' + $cpu) }
            $ram = (Get-CimInstance Win32_ComputerSystem -OperationTimeoutSec 4 -ErrorAction SilentlyContinue).TotalPhysicalMemory
            if ($ram) { Write-Output ('ram|' + [Math]::Round($ram / 1GB)) }
            Get-CimInstance Win32_VideoController -OperationTimeoutSec 4 -ErrorAction SilentlyContinue | ForEach-Object { $_.Name + '|' + $_.AdapterRAM + '|' + $_.DriverVersion }
        "#;
        if let Some(t) = run("powershell", &["-NoProfile", "-NonInteractive", "-Command", query]) {
            for line in t.lines().filter(|l| l.contains('|')) {
                if let Some(cpu) = line.strip_prefix("cpu|") {
                    hw.cpu = cpu.trim().to_owned();
                    continue;
                }
                if let Some(ram) = line.strip_prefix("ram|") {
                    hw.ram_gb = ram.trim().parse().ok();
                    continue;
                }
                let f: Vec<&str> = line.split('|').collect();
                let name = f[0].trim().to_string();
                if name.is_empty() || name.to_lowercase().contains("basic") || hw.gpus.iter().any(|g| g.name == name) {
                    continue;
                }
                let v = vendor_of(&name);
                if v == "nvidia" && hw.gpus.iter().any(|g| g.vendor == "nvidia") {
                    continue;
                }
                hw.gpus.push(Gpu {
                    vram_mb: f.get(1).and_then(|x| x.trim().parse::<u64>().ok()).map(|b| b / 1_048_576).filter(|m| *m > 0),
                    driver: f.get(2).map(|x| x.trim().to_string()),
                    vendor: v,
                    name,
                    cuda: None,
                });
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        hw.cpu = run("sysctl", &["-n", "machdep.cpu.brand_string"]).unwrap_or_default().trim().to_string();
        hw.ram_gb = run("sysctl", &["-n", "hw.memsize"]).and_then(|t| t.trim().parse::<u64>().ok()).map(|b| b / 1_073_741_824);
        let apple = hw.arch == "aarch64";
        hw.gpus.push(Gpu {
            name: if apple { format!("{} GPU", hw.cpu) } else { "GPU Mac (Intel)".into() },
            vendor: if apple { "apple".into() } else { "other".into() },
            vram_mb: None,
            driver: None,
            cuda: None,
        });
    }
    hw
}

/// Where the worker program for a backend lives: next to the app, its resources, or the dev build.
pub fn worker_path(resource_dir: Option<&Path>, backend: &str) -> Option<PathBuf> {
    let name = format!("voxtake-gpu-{backend}{}", std::env::consts::EXE_SUFFIX);
    let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf()));
    let mut cands: Vec<PathBuf> = vec![];
    if let Some(r) = resource_dir {
        cands.push(r.join("binaries").join(&name));
        cands.push(r.join(&name));
    }
    if let Some(d) = &exe_dir {
        cands.push(d.join("binaries").join(&name));
        cands.push(d.join(&name));
        // dev: src-tauri/target/debug -> src-tauri/binaries
        if cfg!(debug_assertions) {
            cands.push(d.join("../../binaries").join(&name));
        }
    }
    cands.into_iter().find(|p| p.exists())
}

pub fn cuda_installed() -> bool {
    let dir = cuda_dir();
    CUDA_DLLS.iter().all(|d| dir.join(d).is_file())
}

fn model_for_vram(mb: Option<u64>) -> &'static str {
    match mb.unwrap_or(0) {
        m if m >= 7_000 => "large-v3-turbo",
        m if m >= 3_500 => "large-v3-turbo-q5_0",
        m if m >= 2_000 => "medium-q5_0",
        _ => "small",
    }
}

pub fn plan(hw: &Hardware, resource_dir: Option<&Path>) -> Plan {
    let nvidia = hw.gpus.iter().find(|g| g.vendor == "nvidia");
    let cpu_model = if hw.threads >= 12 { "small" } else { "small-q5_1" };

    if hw.os == "macos" {
        let apple = hw.arch == "aarch64";
        return Plan {
            backend: "metal".into(),
            title: if apple { "Metal (Apple Silicon)".into() } else { "Metal".into() },
            detail: "Відеокарта Mac працює через Metal, він уже вбудований у VoxTake. Нічого встановлювати не треба.".into(),
            download_mb: 0,
            worker_found: true,
            installed: true,
            installable: false,
            recommended_model: if apple && hw.ram_gb.unwrap_or(8) >= 16 { "large-v3-turbo".into() } else { "small".into() },
            action_url: None,
        };
    }
    if let Some(g) = nvidia {
        let major: u32 = g.driver.as_deref().and_then(|d| d.split('.').next()).and_then(|x| x.parse().ok()).unwrap_or(0);
        // The major in a four-part WMI driver version is not a CUDA driver branch.
        if major > 0 && major < 527 && g.driver.as_deref().is_some_and(|s| s.matches('.').count() <= 1) {
            return Plan {
                backend: "cpu".into(),
                title: "Онови драйвер NVIDIA".into(),
                detail: format!("{}: драйвер {} застарий для CUDA 12. Після оновлення натисни «Перевірити ще раз».", g.name, g.driver.clone().unwrap_or_default()),
                download_mb: 0,
                worker_found: false,
                installed: false,
                installable: false,
                recommended_model: cpu_model.into(),
                action_url: Some("https://www.nvidia.com/drivers".into()),
            };
        }
        let worker = worker_path(resource_dir, "cuda").is_some();
        let installed = cuda_installed();
        return Plan {
            backend: "cuda".into(),
            title: format!("CUDA на {}", g.name),
            detail: format!(
                "Драйвер {}{}. {}{}",
                g.driver.as_deref().unwrap_or("NVIDIA"),
                g.cuda.as_ref().map(|c| format!(", підтримує CUDA до {c}")).unwrap_or_default(),
                if installed { "Локальні бібліотеки CUDA встановлено." } else { "VoxTake може завантажити бібліотеки CUDA 12.9 від NVIDIA у власну папку." },
                if worker { "" } else { " У цій збірці немає GPU-модуля voxtake-gpu-cuda: збери його (README) або встанови повну версію." }
            ),
            download_mb: if installed { 0 } else { 530 },
            worker_found: worker,
            installed,
            installable: worker,
            recommended_model: model_for_vram(g.vram_mb).into(),
            action_url: None,
        };
    }
    if let Some(g) = hw.gpus.iter().find(|g| g.vendor == "amd" || g.vendor == "intel") {
        let worker = worker_path(resource_dir, "vulkan").is_some();
        return Plan {
            backend: if worker { "vulkan".into() } else { "cpu".into() },
            title: if worker { format!("Vulkan на {}", g.name) } else { format!("{}: поки процесор", g.name) },
            detail: if worker {
                "Vulkan іде разом із драйвером відеокарти, докачувати нічого не треба.".into()
            } else {
                "Для AMD та Intel потрібен Vulkan-модуль, у цій збірці його ще немає. Розпізнавання працює на процесорі.".into()
            },
            download_mb: 0,
            worker_found: worker,
            installed: worker,
            installable: false,
            recommended_model: if worker { model_for_vram(g.vram_mb).into() } else { cpu_model.into() },
            action_url: None,
        };
    }
    Plan {
        backend: "cpu".into(),
        title: "Процесор".into(),
        detail: format!("Відеокарти для прискорення не знайдено. {} потоків процесора.", hw.threads),
        download_mb: 0,
        worker_found: false,
        installed: true,
        installable: false,
        recommended_model: cpu_model.into(),
        action_url: None,
    }
}

fn sha256_file(p: &Path) -> Result<String> {
    let mut f = std::fs::File::open(p)?;
    let mut h = Sha256::new();
    std::io::copy(&mut f, &mut h)?;
    Ok(format!("{:x}", h.finalize()))
}

/// Download the CUDA runtime DLLs from NVIDIA, verify, unpack into cuda_dir().
pub async fn install_cuda(mut progress: impl FnMut(&str, u64, u64)) -> Result<()> {
    use futures_util::StreamExt;
    use tokio::io::AsyncWriteExt;
    let client = reqwest::Client::builder()
        .user_agent(concat!("VoxTake/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(std::time::Duration::from_secs(20))
        .read_timeout(std::time::Duration::from_secs(90))
        .build()?;
    let manifest: serde_json::Value = client.get(CUDA_REDIST).send().await?.error_for_status()?.json().await?;
    let base = CUDA_REDIST.rsplit_once('/').map(|x| x.0).unwrap_or_default();
    let tmp = gpu_dir().join("download");
    tokio::fs::create_dir_all(&tmp).await?;
    tokio::fs::create_dir_all(cuda_dir()).await?;
    let parts = ["cuda_cudart", "libcublas"];
    let total: u64 = parts
        .iter()
        .filter_map(|k| manifest[*k]["windows-x86_64"]["size"].as_str().and_then(|s| s.parse::<u64>().ok()))
        .sum();
    let mut done_before = 0u64;
    for k in parts {
        let entry = &manifest[k]["windows-x86_64"];
        let rel = entry["relative_path"].as_str().ok_or_else(|| anyhow!("{k}: немає у маніфесті NVIDIA"))?;
        let want = entry["sha256"].as_str().unwrap_or_default().to_string();
        let file = tmp.join(format!("{k}.zip"));
        let ok_already = file.exists() && sha256_file(&file).map(|h| h == want).unwrap_or(false);
        if !ok_already {
            let resp = client.get(format!("{base}/{rel}")).send().await?.error_for_status()?;
            let mut f = tokio::fs::File::create(&file).await?;
            let mut s = resp.bytes_stream();
            let mut got = 0u64;
            let mut last = 0u64;
            while let Some(chunk) = s.next().await {
                let chunk = chunk?;
                f.write_all(&chunk).await?;
                got += chunk.len() as u64;
                if got - last > 1 << 20 {
                    progress("download", done_before + got, total);
                    last = got;
                }
            }
            f.flush().await?;
        }
        progress("verify", done_before, total);
        let have = sha256_file(&file)?;
        if have != want {
            let _ = std::fs::remove_file(&file);
            return Err(anyhow!("{k}: контрольна сума не збіглась, файл видалено"));
        }
        done_before += entry["size"].as_str().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
        progress("unpack", done_before, total);
        let dst = cuda_dir();
        let f2 = file.clone();
        tokio::task::spawn_blocking(move || unpack_dlls(&f2, &dst)).await??;
        let _ = std::fs::remove_file(&file);
    }
    if !cuda_installed() {
        return Err(anyhow!("після розпакування бракує бібліотек CUDA"));
    }
    progress("done", total, total);
    Ok(())
}

fn unpack_dlls(zip_path: &Path, dst: &Path) -> Result<()> {
    let mut z = zip::ZipArchive::new(std::fs::File::open(zip_path)?).context("архів NVIDIA пошкоджений")?;
    for i in 0..z.len() {
        let mut e = z.by_index(i)?;
        let name = e.name().replace('\\', "/");
        let base = name.rsplit('/').next().unwrap_or_default();
        if name.contains("/bin/") && let Some(fname) = CUDA_DLLS.iter().find(|f| f.eq_ignore_ascii_case(base)) {
            let mut out = tempfile::NamedTempFile::new_in(dst)?;
            std::io::copy(&mut e, &mut out)?;
            out.as_file().sync_all()?;
            out.persist(dst.join(fname))?;
        }
    }
    Ok(())
}

pub fn remove_cuda() -> Result<()> {
    for file in CUDA_DLLS {
        let path = cuda_dir().join(file);
        if path.is_file() {
            std::fs::remove_file(path)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    /// prints what the machine has: cargo test --lib gpu_detect -- --ignored --nocapture
    #[test]
    #[ignore]
    fn gpu_detect() {
        let hw = super::detect();
        println!("{}", serde_json::to_string_pretty(&hw).unwrap());
        println!("{}", serde_json::to_string_pretty(&super::plan(&hw, None)).unwrap());
    }

    /// downloads ~555 MB from NVIDIA: cargo test --lib gpu_install_cuda -- --ignored --nocapture
    #[test]
    #[ignore]
    fn gpu_install_cuda() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let mut last = String::new();
        rt.block_on(super::install_cuda(|stage, done, total| {
            if stage != last {
                println!("{stage} {} / {} MB", done >> 20, total >> 20);
                last = stage.to_string();
            }
        }))
        .unwrap();
        for d in super::CUDA_DLLS {
            assert!(super::cuda_dir().join(d).exists(), "{d}");
        }
    }
}
