# Kerno

Your Windows PC's health in one glance, as a desktop app or in the terminal.

**[Download for Windows](https://github.com/jayjayandcattos/Kerno/releases/latest)** (single `Kerno.exe`, no installer)

## What it shows

The desktop app has a sidebar with these pages, plus a top bar with a **notification bell** (red unread badge, dropdown of recent alerts) and a **settings gear**. Cards fade and slide in when the app opens or you switch pages; this is skipped when Windows' "Animation effects" setting is off.

- **Overview:** live health banners, battery ring, CPU / Memory / GPU / Security tiles, virtual memory and RAM health cards
- **Battery:** charge ring, signed charge/discharge watts, health, cycles, charge / full / design capacity, voltage, temperature, time to full or empty, chemistry and model, charge and power-draw history, plus a **charge-limit reminder** that tells you when to unplug
- **Performance:** CPU, RAM and GPU rings, sparklines, top apps by RAM or CPU (grouped, so Chrome is one row, not 30), virtual memory breakdown, and **RAM health**: memory pressure, biggest users, apps whose memory keeps climbing (possible leaks), installed sticks and speed, single-channel / mismatched-speed advice, last Windows Memory Diagnostic result, plus buttons to open **Mem Reduct** and Windows Memory Diagnostic
- **Security:** a read-only audit scored out of 100, with what to fix
- **Network:** live download / upload, ping with average, jitter and packet loss, apps with the most open connections
- **Storage:** free space on every drive, and **clean up**: temporary files (`%TEMP%`) and the Recycle Bin
- **Gaming:** Valorant readiness (TPM 2.0, Secure Boot, Vanguard driver), FPS checks (power plan, Game Mode, Game Bar recording), **Roblox** (running or not, its memory and CPU, frame-rate cap, graphics level, fullscreen, Bloxstrap/Fishstrap launcher, starts-with-Windows check, memory headroom, clear old Roblox logs), background launchers
- **Startup:** apps that launch with Windows, system specs, recent crashes and problem devices
- **Notifications:** the notification centre, with snooze and dismiss
- **Settings:** everything below

## Notifications instead of warnings

Problems show up as notifications, not just a list:

- **Live alerts** with debounce and cooldown: high CPU or RAM, hot GPU, low disk, no internet, high ping, packet loss or jitter, running on battery, battery saver, low battery, **charging past your charge limit**, worn battery, long uptime
- **Startup findings:** failing Valorant / FPS checks, security audit failures, too many startup apps, recent crashes, devices with driver problems, pending Windows Update restart, worn battery
- **Banners** appear at the top of Overview while a problem is active and clear on their own when it goes away; the notification centre keeps everything until you dismiss or clear it
- **Snooze** for a configurable time, **dismiss**, **quiet hours** (also works across midnight), and per-category mute
- Thresholds for every rule are adjustable in Settings

## Clean up

Everything here runs only when you click it and confirm:

- **Temporary files:** deletes files in `%TEMP%` older than 24 hours. Files in use are skipped. It never follows links or junctions out of the folder, and never deletes the folder itself.
- **Recycle Bin:** empties it permanently, after a dialog that says it can't be undone.
- **Roblox logs:** deletes Roblox log files older than 24 hours.

Mem Reduct and Windows Memory Diagnostic are separate programs: Kerno only opens them, and Windows asks for admin permission itself.

## Virtual memory

Alongside physical RAM, Kerno shows commit charge (in use, limit, peak), page file usage, system cache and a memory-pressure rating, so you can see when the page file is doing the heavy lifting.

## Security audit

Read-only checks, each with a severity and a fix:

- Microsoft Defender real-time protection, antivirus and signature age
- Windows Firewall (domain, private, public profiles)
- User Account Control (UAC)
- Remote Desktop enabled
- SMBv1 enabled
- Blank-password limit
- Risky ports listening (FTP, Telnet, RDP, VNC, WinRM)
- Pending update restart and update history age
- Secure Boot

Each failure costs points; the score is 100 minus failed weights. Checks that can't be read on your machine show as "Couldn't check" and never lower the score.

## Customization

- **Theme:** Auto (follows Windows), Light or Dark
- **Accent colour:** blue, purple, pink, orange, green, teal or graphite
- **Density:** comfortable or compact
- **Text size:** scale from 85% to 135%
- **Solid background** toggle (turns off the gradient)
- **Units:** Celsius / Fahrenheit, bytes / bits for network speeds
- **Refresh interval:** 1 to 10 seconds
- **Pages:** hide any page you don't use
- **Layout:** number of top apps, ping host, show or hide launchers
- **Notifications:** banners on/off, snooze length, quiet hours, muted categories
- **Alert thresholds:** CPU, RAM, GPU temperature, free disk, ping, battery low, charge limit, battery health, debounce, cooldown, uptime
- **Presets:** Default, Minimal, Gamer, Battery, Security
- **Reset to defaults** in one click

Settings are saved to `%APPDATA%\Kerno\config.json`.

## Terminal

The terminal version has the same data: live stats, virtual memory, battery details (watts, health, capacity) and a Security section with `[OK]` / `[!!]` / `[--]` marks.

## Run from source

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

- **Read-only by default.** Kerno only reads system info. The only things it ever deletes are the cleanup items above, and only after you confirm.
- **One file saved.** Your settings in `%APPDATA%\Kerno\config.json`. No logs, no telemetry.
- **Network:** a ping to your configured host (default `1.1.1.1`). Nothing else, no uploads.
- **No paths shown.** Startup apps are listed by name only, since their paths include your Windows user name.
- Windows checks call built-in tools (`tpmtool`, `reg`, `sc`, `netstat`, `ping`, `wevtutil`, `pnputil`, `powercfg`, `nvidia-smi`, `powershell`) by their full `System32` path, so a fake exe elsewhere can't be run instead.
- **Nothing is changed by the security checks.** They only read settings and status. Roblox settings are read from its own files, never edited.

## Limits

- Battery charge caps are firmware-level and vendor-specific. Kerno can't set a limit; it tracks the limit you set in your vendor app (or the 80% default) and reminds you to unplug.
- Some laptops don't report battery cycles, temperature or time remaining. Those fields show as unavailable instead of guessing.
- Some security checks (firewall, UAC, Secure Boot, update history) rely on the registry and PowerShell. If your policy blocks them, they show as "Couldn't check".
- Per-app download/upload speed needs admin-level tracing, so Kerno shows open connections per app instead.
- GPU usage is NVIDIA only for now.
- Startup apps come from the registry Run keys; Startup-folder shortcuts aren't counted.
- Windows checks read English tool output; on other display languages some may show as failing.

## License

MIT
