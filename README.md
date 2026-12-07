# PcStat

Your PC's health in one glance, in the terminal.

- CPU and RAM usage, color-coded bars
- Free space on every drive
- Top 10 apps eating your RAM (grouped, so Chrome is one row, not 30)
- **Valorant ready?** checks TPM 2.0, Secure Boot and the Vanguard (`vgk`) driver

## Run

Needs [Rust](https://rustup.rs).

```sh
cargo run --release            # one snapshot
cargo run --release -- --watch # live, refreshes every 2s
```

No admin rights needed.

## Privacy and security

- **Read-only.** PcStat only reads system info. It changes nothing.
- **No network.** It never connects to the internet, no telemetry.
- **Writes nothing.** No logs, no config files, nothing saved.
- Windows checks call `tpmtool`, `reg` and `sc` by their full `System32` path, so a fake exe elsewhere can't be run instead.

## License

MIT
