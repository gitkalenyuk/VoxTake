GPU workers bundled with the app (built, not committed):

- `voxtake-gpu-cuda.exe` — `cargo build --release --features cuda --manifest-path gpu-worker/Cargo.toml`, then copy from `gpu-worker/target/release/voxtake-gpu.exe`
- `voxtake-gpu-vulkan.exe` — the same with `--features vulkan` (needs the Vulkan SDK)

The CUDA runtime DLLs are not bundled: the app downloads them from NVIDIA on the "Налаштувати відеокарту" button.
