# PcStat

Your PC's health in one glance, in the terminal.

- **Specs:** OS, CPU (cores/threads), RAM, GPUs, uptime
- **Usage:** CPU, RAM and NVIDIA GPU (load, VRAM, temperature) with color-coded bars
- **Disks:** free space on every drive
- **Network:** live download / upload speed, ping, and which apps have the most open connections
- **Top 10 apps** eating your RAM (or CPU with `--cpu`), grouped so Chrome is one row, not 30
- **Launchers** running in the background (Steam, Epic, Battle.net, ...)
- **Valorant ready?** checks TPM 2.0, Secure Boot and the Vanguard (`vgk`) driver
- **Problems:** one list of everything wrong: full RAM/disk, hot GPU, high ping or no internet, crashes in the last 7 days, devices with driver problems, pending Windows Update restart, long uptime

## Run

Needs [Rust](https://rustup.rs).

```sh
cargo run --release                  # one snapshot
cargo run --release -- --watch       # live, refreshes every ~2s
cargo run --release -- --watch --cpu # sort apps by CPU instead of RAM
```

No admin rights needed.

## Privacy and security

- **Read-only.** PcStat only reads system info. It changes nothing.
- **Almost no network.** The only traffic is one ping to `1.1.1.1` per refresh. No telemetry, no uploads.
- **Writes nothing.** No logs, no config files, nothing saved.
- Windows checks call built-in tools (`tpmtool`, `reg`, `sc`, `netstat`, `ping`, `wevtutil`, `pnputil`, `nvidia-smi`) by their full `System32` path, so a fake exe elsewhere can't be run instead.

## Limits

- Per-app download/upload speed needs admin-level tracing, so PcStat shows open connections per app instead.
- GPU usage is NVIDIA only for now.
- Windows checks read English tool output; on other display languages they may show as failing.

## License

MIT
