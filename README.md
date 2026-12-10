<div align="center">

<img src="website/assets/studio-wide.webp" alt="VoxTake Studio" width="760" />

# VoxTake

**Караоке-студія озвучки з авто-відкатом, 31 стилем зачитки, локальним Whisper GPU (CUDA / Metal) та AI-помічником Воксі.**  
*Open-source karaoke-style voiceover recorder with live tempo/intonation checking, seamless phrase rollback, local GPU Whisper, and EBU R128 mastering.*

[![Website](https://img.shields.io/badge/Website-gitkalenyuk.github.io%2FVoxTake-d91f38?style=for-the-badge)](https://gitkalenyuk.github.io/VoxTake/)
[![Release](https://img.shields.io/github/v/release/gitkalenyuk/VoxTake?style=for-the-badge&color=1f2937)](https://github.com/gitkalenyuk/VoxTake/releases/latest)
[![Platform](https://img.shields.io/badge/OS-Windows%20x64%20%7C%20macOS%20(Silicon%20%26%20Intel)-0f172a?style=for-the-badge)](https://github.com/gitkalenyuk/VoxTake/releases/latest)
[![License: MIT](https://img.shields.io/badge/License-MIT-34d399?style=for-the-badge)](LICENSE)

[**🌐 Сайт проєкту**](https://gitkalenyuk.github.io/VoxTake/) · [**⬇️ Завантажити (Windows & macOS)**](https://github.com/gitkalenyuk/VoxTake/releases/latest) · [**📖 Специфікація**](SPEC.md) · [**🤝 Внесок (Contributing)**](CONTRIBUTING.md)

</div>

---

## ⬇️ Завантаження (Windows і macOS)

| Платформа | Архітектура | Прискорення | Формат | Посилання |
|---|---|---|---|---|
| **Windows 10/11** | `x86_64` | NVIDIA CUDA + CPU | Інсталятор `.exe` | [**GitHub Releases**](https://github.com/gitkalenyuk/VoxTake/releases/latest) |
| **macOS** | Apple Silicon (`M1–M4`) | Apple Metal | Образ `.dmg` | [**GitHub Releases**](https://github.com/gitkalenyuk/VoxTake/releases/latest) |
| **macOS** | Intel (`x86_64`) | Metal / CPU | Образ `.dmg` | [**GitHub Releases**](https://github.com/gitkalenyuk/VoxTake/releases/latest) |

> **Примітка для macOS:** Оскільки це відкрита збірка без платного підпису Apple Developer ID, після копіювання `VoxTake.app` у «Програми» виконай у Терміналі один раз:
> ```bash
> xattr -cr /Applications/VoxTake.app
> ```

---

## ✨ Основні можливості

- **Живий телесуфлер + караоке-трекінг:** розпізнає голос у реальному часі (Whisper GPU/CPU або хмарні рушії), підсвічує прочитані слова, малює криву інтонації та показує бігунок ідеального темпу.
- **Авто-відкат без зупинки запису:** якщо фраза прозвучала занадто монотонно, зашвидко або з пропуском слова — лунає тихий «тік», суфлер плавно повертає фокус на початок фрази, а невдалі дублі відправляються в кошик.
- **Автоматичне вирізання повторів і слів-паразитів:** перезачитав шматок прямо в процесі? Алгоритм вирівнювання сам знаходить дублі-повтори всередині фрази та склеює чистий дубль.
- **31 вбудований стиль + зняття стилю з аудіо:** темп, паузи, діапазон інтонації та щільність. Можна підкрутити будь-який пресет або перетягнути власний `MP3/WAV/M4A` референс. Інтерфейс автоматично підлаштовує студійне освітлення (`crimson` / `amber` / `emerald` / `coral`) під обраний стиль.
- **Локальний мастеринг і субтитри:** 80 Hz high-pass, спектральне шумозаглушення, tone-match EQ, компресія під стиль, нормалізація EBU R128 (`LUFS`) та експорт `final.wav` + `final.srt`.
- **AI-помічник Воксі (Voxie):** анімований гід 4 мовами (`UK / EN / RU / IT`), який допомагає на старті налаштувати мікрофон і модель.

---

## 📸 Інтерфейс

| Сцена запису та телесуфлер | 31 стиль зачитки | Менеджер дублів і хвилеформа |
|---|---|---|
| ![Сцена VoxTake](docs/stage.png) | ![Стилі VoxTake](docs/styles.png) | ![Дублі VoxTake](docs/takes.png) |

---

## ⌨️ Гарячі клавіші

Глобальні комбінації працюють навіть коли VoxTake згорнуто у системний трей (налаштовуються у вкладці «Налаштування»):

| Дія | Глобальна (за замовч.) | На Сцені (активне вікно) |
|---|---|---|
| Старт / стоп запису | `Ctrl+Alt+R` | `Space` |
| Пауза | `Ctrl+Alt+P` | `P` |
| Відкат на початок фрази | `Ctrl+Alt+Backspace` | `Backspace` |
| Наступна / попередня фраза | `Ctrl+Alt+→` / `Ctrl+Alt+←` | `→` / `←` |
| Цей дубль хороший | `Ctrl+Alt+Enter` | `Enter` |
| Шпаргалка по клавішах | — | `?` |

---

## 🧱 Архітектура

- **`src-tauri/src/`** — Rust + Tauri 2 бекенд:
  - `session.rs` — рушій запису, авто-відкату, відбору кращих дублів;
  - `whisper_run.rs`, `stt.rs`, `cloud.rs` — локальний Whisper (CUDA / Metal / CPU) та хмарні STT (Deepgram, OpenAI, ElevenLabs, Groq, AssemblyAI, Azure, Google);
  - `align.rs`, `take.rs` — DTW-вирівнювання слів, оцінка темпу/інтонації, вирізання повторів;
  - `dsp.rs`, `export.rs` — DSP-обробка (HPF 80 Гц, denoise, tone-match EQ, LUFS, `.srt`);
  - `gpu-worker/` — ізольований CUDA-процес для Windows (`voxtake-gpu-cuda.exe`, збирається в CI).
- **`src/`** — легкий фронтенд на TypeScript + Vite (без важких фреймворків) із 3 вікнами (`index.html`, `prompter.html`, `takes.html`).
- **`website/`** — промосайт на GitHub Pages із 3-сценним 3D-паралаксом і прозорими `.webp`-шарами (`0.91 MB`).

---

## 🛠️ Локальна збірка та розробка

### Вимоги
- **Node.js 22+**, **Rust (stable)**
- **Windows:** Visual Studio Build Tools (C++ та CMake) і `pip install libclang` (див. [src-tauri/.cargo/config.toml.example](src-tauri/.cargo/config.toml.example))
- **macOS:** Xcode Command Line Tools (`xcode-select --install`) та `brew install cmake`

### Команди

```bash
npm ci
npm run tauri dev
```

Збірка інсталятора для поточної ОС (`.exe` на Windows, `.dmg` на macOS з Metal):

```bash
npm run tauri build
```

Запуск модульних тестів та лінтера Rust:

```bash
cd src-tauri
cargo test --lib
cargo clippy --lib -- -W clippy::all -D warnings
```

---

## 📄 Ліцензія

Проєкт розповсюджується за ліцензією [**MIT License**](LICENSE).
