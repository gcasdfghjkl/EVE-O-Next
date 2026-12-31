# EVE-O Next

**English** · [简体中文](./README.zh-CN.md)

## Performance with 7 live EVE clients

| Preview tool in the system tray | EVE-O Preview Asuna 10.1.0.34 | EVE-O Next 1.1.0 | Reduction |
| --- | ---: | ---: | ---: |
| Average CPU | 1.616% | **0.074%** | **95.4%** |
| Private working set | 178.26 MiB | **8.66 MiB** | **95.1%** |
| Private bytes | 348.48 MiB | **12.06 MiB** | **96.5%** |
| Total working set | 384.79 MiB | **40.85 MiB** | **89.4%** |
| CPU, 95th percentile | 1.902% | **0.149%** | **92.1%** |

Both tools kept seven thumbnails visible with settings closed. These figures cover the preview tools and their child processes, not the games or their frame rates.

<details>
<summary>Test setup and limitations · December 30, 2026</summary>

- Windows 11, Ryzen 7 9800X3D (16 logical processors), RTX 5080. Both tools used 192 × 108 previews and a 500 ms interval, with combat logs on and FPS limiting off.
- One run per tool, one after the other: 31 samples over about 60 seconds each. CPU is the share of total machine capacity. Memory figures are averages. Asuna's sidecar is included; EVE, Robin inside the game, DWM and GPU usage are excluded.
- Next used grouped previews, automatic CPU affinity and aspect-ratio locking; Asuna did not. In-game activity varied. This was a comparison of two real setups, not a controlled benchmark of the latest release.

</details>

## Overview

Keep your EVE Online clients in view without cycling through Alt+Tab. Click a live thumbnail to focus a pilot, use a hotkey to step through a fleet, or drag a whole group of previews onto a second monitor.

**[Download for Windows x64](https://github.com/gcasdfghjkl/EVE-O-Next/releases/latest/download/eve-o-next.exe)** · [Release notes & checksums](https://github.com/gcasdfghjkl/EVE-O-Next/releases/latest) · [Quick start](#quick-start)

Windows 10 / 11 x64 · Portable EXE · Rust · By black meow cat · [WTFPL](./LICENSE)

![Fleet overview showing example pilots, systems, and combat readings](./docs/overview.en.png)

## Quick start

1. Save `eve-o-next.exe` in its own writable folder. No installer or .NET runtime is needed. The settings window uses Microsoft Edge WebView2.
2. Run EVE in **Fixed Window** or **Windowed** mode. Exclusive fullscreen does not support live DWM previews. Exit any older EVE-O Preview instance to avoid hotkey conflicts.
3. Open **Thumbnails → Docks**, choose your online clients or a cycle group, check the numbered order, and select **Group now**. Right-drag any member to move the entire group.
4. Set up **Hotkeys → Cycle groups** to switch clients in your preferred order. Coming from EVE-O Preview? Import your existing folder under **Settings → Profiles**.

To update, fully exit the app and replace the EXE in the same folder. Keep your profiles and settings. If the app starts in the tray, click its icon or run the same EXE again to open settings.

### Check a download

Compare `Get-FileHash .\eve-o-next.exe -Algorithm SHA256` in PowerShell with `SHA256SUMS.txt` from the [same release](https://github.com/gcasdfghjkl/EVE-O-Next/releases/latest). Starting with v1.1.3, the release EXE carries a **self-signed** SHA-256 Authenticode signature from `black meow cat`. Windows may still show an unknown publisher. This is not a public CA endorsement. [Check the certificate fingerprint](./docs/signing.md) without installing it.

## Working with a fleet

| To… | Do this |
| --- | --- |
| Move a group across monitors | Right-drag any member. Hold **Shift** to bypass snapping. |
| Move just one pilot | Hold **Alt** before right-dragging. With drag docking enabled, drop onto the numbered green slot to insert there, or right-drag back without Alt to restore the previous order. |
| Mix ultrawide and standard clients | Choose **Fit to game aspect** in **Thumbnails → Docks**. Each preview uses its own game area. |
| Change the order | Drag rows under **Windows → Clients**. Shared pilots follow the new order in docks and cycle groups. Undo up to 25 layout changes. |
| Show the system, DPS or repairs | Point **Runtime → Logs & alerts** at `Documents\EVE\logs`. Customize each layer under **Thumbnails → Text layers**. |
| Switch language or theme | Open **Settings → Appearance**. Press **Ctrl+K** to search settings in English or Simplified Chinese. |

## What runs in the background

Windows DWM provides live thumbnails. The settings webview closes when you return to the tray. The app reads English and Simplified Chinese game and local chat logs incrementally, without maintaining a separate combat database. Windows audio sessions let you lower the volume of background clients.

Previews, focus switching, log overlays and background volume control run outside the game. **Optional DX11 frame limiting and selective Wwise muting load the bundled Robin module into the game process.** Review the [EVE Online EULA](https://www.eveonline.com/legal/eula) and server rules before using third-party software. This tool switches focus to one client at a time. It does not broadcast inputs or automate gameplay.

## Build from source

On Windows x64 with a stable Rust toolchain and its linker, run:

```powershell
powershell -ExecutionPolicy Bypass -File .\build_release.ps1
```

The script tests both Rust crates, builds the companion and host, checks the EXE's Windows version information, and runs `--self-test`. It backs up the previous build under `dist\versions` before replacing `dist\rust\eve-o-next.exe`. Local builds are unsigned unless [signing is configured](./docs/signing.md). Run `python tests/workspace.py` with Python 3 and Edge to exercise the offline UI.

See [the architecture and IPC contract](./CONTRACT.md) for the WebView2 bridge, settings format and companion protocol.

## Credits and license

EVE-O Next is an independent Rust implementation inspired by EVE-O Preview. Thanks to [StinkRay](https://forums.eveonline.com/t/4202), [Phrynohyas Tig-Rah](https://github.com/Phrynohyas/eve-o-preview), [Aura Asuna](https://github.com/EveOPlus/eve-o-preview), Makari Aeron, CCP FoxFour and the wider EVE community.

EVE Online is a trademark of CCP hf. This community project is not affiliated with or endorsed by CCP. Copyright © 2026 black meow cat. [WTFPL v2](./LICENSE).
