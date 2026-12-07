# Kerno

Your Windows PC's health in one glance, as a desktop app or in the terminal.

- **Problems first:** one list of everything worth fixing (see below)
- **Usage:** CPU, RAM, NVIDIA GPU (load, VRAM, temperature) and battery, color-coded
- **Disks:** free space on every drive
- **Network:** live download / upload speed, ping with average, jitter and packet loss, and which apps have the most open connections
- **Top 10 apps** by RAM or CPU, grouped so Chrome is one row, not 30
- **Launchers** running in the background (Steam, Epic, Battle.net, ...)
- **Valorant ready?** TPM 2.0, Secure Boot and the Vanguard (`vgk`) driver
- **FPS:** power plan, Game Mode, Xbox Game Bar background recording
- **Startup apps** that launch with Windows
- **Specs:** OS, CPU cores/threads, RAM, GPUs, uptime

The problems list flags: full RAM or disk, maxed CPU, hot GPU, no internet, high ping, packet loss or jitter, failing Valorant/FPS checks, running on battery or battery saver, worn battery (health under 60%), too many startup apps, crashes in the last 7 days, devices with driver problems, a pending Windows Update restart and long uptime.

## Run

Needs Windows 10/11 and [Rust](https://rustup.rs).

```sh
cargo run --release --bin kerno-gui         # desktop window
cargo run --release --bin kerno             # terminal, one snapshot
cargo run --release --bin kerno -- --watch  # terminal, live (add --cpu to sort apps by CPU)
```

Or install both so they work from anywhere:

```sh
cargo install --path .
kerno-gui
kerno --watch
```

No admin rights needed.

## Privacy and security

- **Read-only.** Kerno only reads system info. It changes nothing.
- **Almost no network.** The only traffic is a ping to `1.1.1.1`. No telemetry, no uploads.
- **Nothing kept.** No logs or config. The battery check writes Windows' battery report to your temp folder and deletes it right away.
- **No paths shown.** Startup apps are listed by name only, since their paths include your Windows user name.
- Windows checks call built-in tools (`tpmtool`, `reg`, `sc`, `netstat`, `ping`, `wevtutil`, `pnputil`, `powercfg`, `nvidia-smi`) by their full `System32` path, so a fake exe elsewhere can't be run instead.

## Limits

- Per-app download/upload speed needs admin-level tracing, so Kerno shows open connections per app instead.
- GPU usage is NVIDIA only for now.
- Startup apps come from the registry Run keys; Startup-folder shortcuts aren't counted.
- Windows checks read English tool output; on other display languages some may show as failing.

## License

MIT
