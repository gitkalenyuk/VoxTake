# Внесок у VoxTake · Contributing

Дякуємо за інтерес до **VoxTake**! Проєкт повністю відкритий за ліцензією MIT.

## Як підготувати середовище

1. Форкни репозиторій і створи гілку від `main`.
2. Переконайся, що встановлені:
   - **Node.js 22+**
   - **Rust (stable)**
   - Windows: Visual Studio Build Tools (C++ + CMake) та `pip install libclang` (скопіюй `src-tauri/.cargo/config.toml.example` у `src-tauri/.cargo/config.toml` за потреби).
   - macOS: Xcode Command Line Tools (`xcode-select --install`) та `brew install cmake`.
3. Встанови залежності та запусти локальні перевірки:

```bash
npm ci
npx tsc --noEmit
npm run build
cd src-tauri && cargo test --lib
```

## Правила для Pull Request

- Описуй коротко суть змін і платформи, на яких перевірено (Windows / macOS).
- Не додавай у коміт бінарні інсталятори (`release/`), `.exe`-воркери (`src-tauri/binaries/*.exe`) або персональні конфіги (`src-tauri/.cargo/config.toml`).
- Запускай `cargo clippy --lib -- -W clippy::all -D warnings` перед відправкою змін у Rust-код.
