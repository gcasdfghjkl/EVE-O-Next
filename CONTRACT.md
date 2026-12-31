# EVE-O Next — Architecture & IPC Contract

- **Author**: `black meow cat`
- **Version**: `1.1.3`
- **License**: `WTFPL`

This contract defines the JSON RPC bridge, configuration schema, and companion NamedPipe protocol shared across:
- `ui/index.html` and `ui/orbit.webp` (embedded offline WebView2 frontend, bilingual `zh-CN` / `en`, 4 themes, 6 sections and 16 pages)
- `rust` (Pure Native Rust x64 Single-File Host: Win32/DWM + WASAPI + Zero-SQLite Telemetry)
- `robin-rs` (Embedded Native Rust x64 DX11 FPS Limiter & Wwise Audio Mute DLL: `Eve-O-Preview.Robin.dll`)

## 1. WebView2 Bridge Transport

- **Frontend → Backend**: `window.chrome.webview.postMessage(JSON.stringify({ id, cmd, payload }))`
- **Backend → Frontend**: `PostWebMessageAsJson(json)` delivering either:
  - Response: `{ "type": "response", "id": "<reqId>", "ok": true, "data": ..., "error": null }`
  - Push Event: `{ "type": "state", "data": <FullAppSnapshot> }` (pushed whenever clients, combat stats, active profile, or region edits change, throttled to <= 4 Hz)
  - Toast/Alert: `{ "type": "toast", "level": "info|ok|warn|error", "message": "..." }`

## 2. FullAppSnapshot JSON Schema (Backend → UI)

```json
{
  "runtime": {
    "engine": "rust",
    "version": "1.1.3",
    "pid": 12345,
    "workingSetMb": 18.4,
    "robinDllPresent": true,
    "robinHookedCount": 3,
    "webviewAutoDestroy": true,
    "uptimeSec": 120
  },
  "global": {
    "language": "zh-CN" | "en",
    "theme": "tactical" | "obsidian" | "aurora" | "light",
    "activeProfile": "Default",
    "profiles": ["Default", "炸鱼", "萨沙"],
    "menuTheme": "obsidian",
    "menuOrder": ["minimize", "minimizeAll", "---", "skipCycle", "---", "move", "resizeAll", "resizeMenu", "undock", "undo"],
    "combat": {
      "enabled": true,
      "directory": "",
      "detectedDirectory": "C:\\Users\\...\\Documents\\EVE\\logs",
      "windowSeconds": 10,
      "flashIncomingDamage": true,
      "flashTarget": "title" | "thumbnail" | "both",
      "flashAnimation": "fade" | "blink",
      "flashOpacityPercent": 25,
      "flashPlayerOnly": false,
      "flashColor": "#FF5B5B",
      "flashSeconds": 2,
      "flashIntervalMs": 450,
      "showIncoming": true,
      "showOutgoing": true,
      "showRepairs": true,
      "showSolarSystem": true,
      "showCombatText": true,
      "sharpText": true,
      "showDamageEvents": true,
      "incomingColor": "#FF7A70",
      "outgoingColor": "#63E6BE",
      "repairColor": "#63B3FF",
      "systemColor": "#C084FC",
      "overlayPosition": "bottom-left",
      "systemPosition": "bottom-left",
      "fontName": "Segoe UI",
      "fontSize": 13,
      "bold": true,
      "outlineColor": "#04060A",
      "outlineWidth": 1,
      "offsetX": 8,
      "offsetY": 6,
      "systemText": {
        "fontName": "Segoe UI", "fontSize": 13, "bold": true,
        "outlineColor": "#04060A", "outlineWidth": 1, "offsetX": 8, "offsetY": 6
      },
      "simulating": false
    }
  },
  "profile": {
    "name": "Default",
    "accentColor": "#38BDF8",
    "minimizeToTray": true,
    "thumbnailRefreshMs": 500,
    "compatibilityMode": false,
    "opacity": 0.85,
    "hideActiveClient": false,
    "minimizeInactiveClients": false,
    "alwaysOnTop": true,
    "hideOnLostFocus": false,
    "hideDelaySec": 2,
    "perClientLayout": false,
    "trackClientWindowPositions": true,
    "thumbnailWidth": 256,
    "thumbnailHeight": 144,
    "minWidth": 160,
    "minHeight": 90,
    "maxWidth": 960,
    "maxHeight": 540,
    "maintainAspectRatio": false,
    "snapEnabled": true,
    "hoverZoomEnabled": false,
    "hoverZoomFactor": 2.0,
    "hoverZoomAnchor": "center",
    "showTitles": true,
    "showFrames": false,
    "highlightActive": true,
    "highlightColor": "#38BDF8",
    "highlightThickness": 3,
    "titleFontName": "Segoe UI",
    "titleFontSize": 13,
    "titleBold": true,
    "titleColor": "#E2F1FF",
    "titleOutlineColor": "#05070B",
    "titleOutlineWidth": 1,
    "titleOffsetX": 8,
    "titleOffsetY": 6,
    "titlePosition": "top-left",
    "skipIndicatorStyle": "slash",
    "skipIndicatorColor": "#FF5B5B",
    "useWindowsHotkeys": false,
    "hotkeysOnRelease": false,
    "cycleLoginHotkey": "",
    "loginThumbnailX": 100,
    "loginThumbnailY": 100,
    "autoCpuAffinity": false,
    "fps": {
      "enabled": true,
      "focused": 120,
      "predicted": 45,
      "background": 25
    },
    "audio": {
      "muteJumpGateTunnel": false,
      "muteLocationBanner": false,
      "customMutedEventIds": [],
      "muteBackgroundClients": false,
      "backgroundVolumePercent": 0
    },
    "cycleGroups": [
      {
        "id": "grp-1",
        "name": "炸鱼",
        "includeLoginClients": true,
        "forwardHotkeys": ["Oemtilde"],
        "backwardHotkeys": [],
        "clients": ["EVE - Wingman Alpha", "EVE - black meow cat"]
      }
    ],
    "regionsEnabled": true,
    "regionDragDocking": true,
    "dockOrder": ["EVE - Wingman Alpha", "EVE - black meow cat"],
    "regions": [
      { "id": "reg-1", "name": "Main Dock", "x": 100, "y": 100, "width": 256, "height": 144, "fitClientAspect": true, "clients": [] }
    ],
    "previewApps": ["Discord", "chrome"],
    "disabledThumbnails": [],
    "priorityClients": ["EVE - black meow cat"],
    "perClientHighlightColors": { "EVE - black meow cat": "#7CFC00" },
    "flatLayout": { "EVE - black meow cat": { "x": 881, "y": 250 } },
    "perClientSizes": {}
  },
  "monitors": [
    { "id": 0, "name": "\\\\.\\DISPLAY1", "x": 0, "y": 0, "width": 2560, "height": 1440, "primary": true }
  ],
  "clients": [
    {
      "hwnd": 123456,
      "pid": 8108,
      "title": "EVE - black meow cat",
      "characterName": "black meow cat",
      "processName": "exefile",
      "isEve": true,
      "isLogin": false,
      "accountId": 12345678,
      "active": true,
      "thumbnailHidden": false,
      "skipped": false,
      "priority": true,
      "robinHooked": true,
      "regionId": null,
      "gameSize": { "width": 2560, "height": 1440 },
      "x": 881, "y": 250, "width": 192, "height": 108,
      "portraitDataUrl": "data:image/jpeg;base64,...",
      "solarSystem": "Jita",
      "incomingDps": 142.5,
      "outgoingDps": 680.2,
      "incomingRep": 45.0,
      "outgoingRep": 0.0,
      "flashing": false
    }
  ],
  "runningApps": [
    { "processName": "chrome", "title": "Google Chrome", "count": 2 }
  ],
  "combatEvents": [
    {
      "time": "06:12:04",
      "character": "black meow cat",
      "direction": "in" | "out",
      "kind": "damage" | "repair" | "system" | "bounty" | "mining" | "ewar",
      "amount": 412,
      "counterparty": "Sansha's Lord",
      "weapon": "Heavy Pulse Laser II",
      "damageType": "EM" | "Thermal" | "Kinetic" | "Explosive" | "Mixed" | "Unknown",
      "text": "..."
    }
  ],
  "allThumbnailsHidden": false,
  "editingRegionsOnScreen": false,
  "canUndoLayout": false
}
```

## 3. Commands (UI → Backend)

- `getState` → returns `FullAppSnapshot`
- `listFonts` → returns `string[]` of installed horizontal GDI font names, deduplicated and filtered for text use. Requested on opening the font picker, never included in snapshots. An empty list selects the UI preset fallback.
- `updateGlobal` `{ patch }` → merges global settings (language, theme, combat, menuTheme, menuOrder) & saves immediately
  - `combat.showSolarSystem` and `combat.showCombatText` independently hide/show overlays without changing log tracking, alerts or individual combat channels. The system name is shown as logged, without a prefix.
  - `combat.systemPosition` and `combat.overlayPosition` are independent nine-point anchors. Loading a pre-1.0.10 file copies the combat anchor for missing/empty system positions and initializes missing `systemText` from the old shared style only once.
  - `combat.sharpText` (default `true`) enables 4×4 grayscale sampling and stroke contrast adjustment for live title, system and combat labels. It applies even to titles with tracking disabled. `false` selects classic native-size rendering.
  - `combat.systemText` holds the system style; the matching flat keys in `combat` style the combat rows. Both use the same units as the profile's `title*` fields: 8–42 pt, outline 0–6 px (0 disables it), X/Y offsets −40 to 80 px (8/6 neutral on centered axes). A shared anchor stacks title → system → combat. Align to Title copies anchor and offsets only.
- `updateProfile` `{ patch }` → merges profile settings & applies live (thumbnails, hotkeys, FPS/audio Robin sync, CPU affinity)
- `switchProfile` `{ name }`
- `createProfile` `{ name, cloneFrom? }`
- `renameProfile` `{ oldName, newName }`
- `deleteProfile` `{ name }`
- `importLegacyProfiles` `{ folderPath }` → imports `Profiles\*\EVE-O Preview.json` & `EVE-O Preview.settings.json` from an existing EVE-O Preview installation
- `openExternalUrl` `{ url }` → opens an allowlisted HTTPS project/credit URL in the default browser
- `toggleAllThumbnails` `{ hidden? }`
- `minimizeAllClients` `{}`
- `activateClient` `{ hwnd }`
- `toggleClientThumbnail` `{ title, disabled }`
- `toggleClientSkip` `{ title }`
- `toggleClientPriority` `{ title, priority }`
- `setClientHighlight` `{ title, color }` (empty clears override)
- `addPreviewApp` `{ processName }`
- `removePreviewApp` `{ processName }`
- `saveClientOrder` `{ titles: string[] }` reorders the supplied roster subset in `dockOrder`, docks and linked cycles. Unlisted titles retain their slots. Titles, not HWND enumeration or PIDs, identify slots.
- `saveCycleGroups` `{ groups, cycleLoginHotkey }` synchronizes changed orders with matching docks without changing dock membership.
- `saveRegions` `{ regions, regionsEnabled, regionDragDocking, reorderDockId? }` sets `reorderDockId` only for explicit reorders, which update the preset. A region may store `sourceCycleId` to follow that specific cycle; otherwise the first cycle containing a title owns it. Legacy profiles seed `dockOrder` from cycles, then remaining dock members.
  - With `regionsEnabled`, right-dragging a member moves its whole region, including when drag-to-dock is disabled. Membership and order do not change. Alt at press moves a single member; `regionDragDocking` allows dropping it in another region. Shift bypasses edge snapping.
  - The editor assigns a title to at most one region. Grouping all online EVE clients or a cycle group sends one `saveRegions` command, not one command per client.
  - `gameSize` is the measured EVE client area (not the thumbnail or window frame), retained for the same minimized window and null if unknown. `fitClientAspect` defaults to false for existing regions. Creating or fitting a dock enables it; manual resizing disables it. Only online, enabled members contribute to row pitch. Measured games keep their individual aspect, using the tallest game at a common width to align rows. If none is measurable, use the profile thumbnail ratio. Fitting changes dimensions, not order or origin.
  - A plain right-drag back restores a known single client to its remembered order. Alt selects an insertion slot in the post-drop grid. A click-through overlay marks the actual destination. Undo restores layout and shared order, not hotkeys or cycle membership.
- `undoLayout` `{}` → `{ ok: boolean }` restores the most recent layout edit. The context menu shares this in-memory stack (up to 25 entries, cleared on profile switch). Check `canUndoLayout` in state events.
- `setRegionEditMode` `{ enabled }`
- `combatSimulate` `{ enabled }`
- `combatReset` `{}`
- `openFolder` `{ target: "profiles" | "logs" | "app" }`
- `exitApp` `{}`

## 4. Robin Native DLL IPC Protocol (`\\.\pipe\EveoRobin_<HWND>`)

100% binary compatible with EVE-O Preview Robin protocol:
- Exported entry: `extern "system" fn Initialize(param: isize) -> u32`
- Commands:
  - `0xA1 0xB2` → Ping → `u8(1)`
  - `0xA1 0xB5` → Capabilities → `u8(2)`
  - `0xA1 0xB6` → Hooks installed → `u8(0|1)`
  - `0xA1 0xB7` → Build identity → `i32(len) + utf8`
  - `0xA1 0xB8` → Audio monitor ready → `u8(0|1)`
  - `0xA1 0xA1` → Query FPS → `0xF1 i32(fg) 0xF2 i32(bg) 0xF3 i32(pred) u8(1)`
  - `0xA2 0xB4 i32(ownerPid)` → Claim ownership + AllowSetForegroundWindow → `u8(1)`
  - `0xA2 0xF1 i32(fg) 0xF2 i32(bg) 0xF3 i32(pred)` → Set FPS limits → `u8(1)`
  - `0xA2 0xC1` → Clear muted audio IDs → `u8(1)`
  - `0xA2 0xC2/0xC3/0xC6 i32(count) u32[count]` → Remove/Add/Replace muted audio IDs → `u8(1)`
  - `0xA2 0xC7 u8(enabled)` → Toggle audio event capture → `u8(1)`
  - `0xA1 0xC4` → Get muted IDs → `i32(count) u32[count]`
  - `0xA1 0xC5` → Get recent audio events → `i32(count) (u32, u64, i64)[count]`
  - `0xA3 0xB1` → PrepareForFocus (250ms boost, no reply)
  - `0xA3 0xB3 i32(timeoutMs)` → Set Predicted focus (no reply)
- Known EVE Wwise Event IDs:
  - Jump Gate Tunnel: `[3689163958, 1537508544, 1768044352]`
  - Location Banner / Asteroid Belt Warp In: `[2377891014, 3090840445]`
