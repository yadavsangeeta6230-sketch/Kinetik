# Contributing to Kinetik Wall

Thanks for contributing!

## Quick checks before opening a PR

```powershell
cargo fmt --all -- --check
cargo check --workspace --locked --target x86_64-pc-windows-msvc
cargo test -p kinetikwall-shared --locked --target x86_64-pc-windows-msvc
cargo build --workspace --release --locked --target x86_64-pc-windows-msvc
```

Keep the daemon (`kinetikwall-daemon`) and studio (`kinetikwall-studio`) separated over named-pipe IPC, avoid introducing browser engines, and keep changes minimal and tested.
