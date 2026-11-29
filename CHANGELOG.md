# Changelog

## v1.0.9r1 (2026-11-29)

A hotfix and polish release over `v1.0.9`, packaged as a single signed **Universal Release APK (`arm64-v8a` + `x86_64`)** (`versionCode 16842766`) for seamless in-place upgrades.

### Highlights & Fixes
- **Animation Editor Improvements**:
  - Added configurable animation length beyond `1.0s` (`Len:` numeric input and `+1s` quick-extend button in the Animation Editor toolbar).
  - Enabled direct 3D viewport limb picking while the Animation Editor is open—tapping a rig limb selects that individual `BasePart` (instead of the whole rig model), and clicking a joint selects its `Part1` limb and switches to `Rotate` for immediate posing.
- **Playtest, Escape Menu & Keyboard/Mouse (KBM)**:
  - Restored the `v1.0.8` Escape Menu (`SettingsHub`) and full-bleed dark scrim layout.
  - Eliminated KBM Playtest camera stuttering by coalescing raw mouse packets, waking the render loop only on empty-to-non-empty transitions, and shortening the Android `PlayWorker` frame grace wait to 3 ms.
  - Boosted KBM mouse look sensitivity to 1:1 desktop parity using raw un-divided `MouseMoved` deltas, and guarded `registerInputDeviceListener` for clean lifecycle handling.
- **StarterGui Properties & 2D UI Parity**:
  - Fixed StarterGui Properties across all new UI classes: touch-scrollable enum popups, v744 enum priority, immediate viewport repaints on property edits, class-filtered `RefPicker`, `UIBlur` / `UIShadow` / `Path2D` / `UIDragDetector` / `UIGradient` defaults, live `StyleQuery` conditions, reverse `Content` twin sync, `UIDragDetector.BoundingUI`, `UICorner` 4-corner display, and read-only layout metrics.
- **Pre-Launch Bootstrapper & Content Auto-Download**:
  - Added automatic `BuiltInPlugins.zip` download and full Studio content cache verification on launch so missing assets download automatically when online.
  - Upgraded the bootstrapper screen with the official Rustudio logo and crisp, sharp Studio-style framing.
- **Crash & ANR Fixes**:
  - Fixed an O(N²) ANR freeze in `normalize_cframe_xml` when opening large Roblox Cloud `.rbxlx` places.
- **CI Cleanup**:
  - Removed unused non-Android CI workflows so builds focus exclusively on the Android Universal APK pipeline.

## v1.0.9 (2026-11-29)

A major Android stability, UI/UX, scripting, and Roblox Studio parity release, packaged as a single signed **Universal Release APK (`arm64-v8a` + `x86_64`)** for seamless in-place upgrades over `v1.0.8`.

### Highlights & New Features
- **Full StarterGui & 2D UI Editor Parity**:
  - Added full 2D viewport editing with resize handles, clamped/flipped rotation handle, Quick Actions bar, multi-select, and snap-to-corner `AnchorPoint` controls.
  - Added full support for `UICorner` (including per-corner radii and `CornerRadius` circle/pill clamping), `UIGradient` (Linear, Radial, Conical, Elliptical, Scale, TileMode), `UIStroke`, `UIBlur`, `UIShadow`, `CanvasGroup` descendant masking/tinting, `UIFlexItem`, `UITableLayout`, `Path2D`, `UIDragDetector`, and `StyleSheet` / `StyleRule` (`@QueryName` & built-in `@*` selectors) / `StyleLink` / `StyleDerive` / `StyleQuery`.
- **Direct Color Pickers & Sequence Editors**:
  - Built touch-friendly landscape dialogs for `ColorSequence` (`UIGradient.Color`) and `NumberSequence` (`UIGradient.Transparency`, particle curves, and attributes), plus direct color pickers for `Color3` / `BrickColor` properties, attributes, and Studio Settings.
- **Luau Scripting, IntelliSense & Live Debugger**:
  - Added 1:1 Roblox Studio-style Luau IntelliSense, inline script diagnostics, `F12` Go-to-Definition, and a live Luau debugger with breakpoints (including `StarterGui` / `StarterPlayerScripts` / `StarterCharacterScripts` / `StarterPack` runtime clone paths), stepping, and paused-line editor highlights.
- **Studio Import System**:
  - Added unified Ribbon/File import with Android SAF support for 3D meshes/models (with PBR `SurfaceAppearance` and 3D Import Settings), Animations (with Mixamo/Blender remapping), Images (`png`/`jpg`/`webp`/`bmp`/`tga`), Audio, and Scripts.
- **Desktop-Grade Android Keyboard & Mouse (KBM)**:
  - Implemented locked mouse pointer capture (`OnCapturedPointerListener`), raw relative look deltas, zero-delay RMB camera look, OTG/Bluetooth hardware keyboard shortcuts (`Ctrl+C/V/X/A/Z/Y/S/D/F/M`, `F5`, `Esc`), and automatic touch-control hiding when KBM is active.
- **Android Pre-Launch Bootstrapper & Crash Forensics**:
  - Added a pre-launch asset bootstrapper with offline recovery dialog and reliable Scoped Storage / MediaStore crash log export to Android `Downloads`.

### Key Fixes & Polish
- **Android Playtest & Input**:
  - Fixed KBM WASD spam keeping the character moving after releasing keys (fast-pathed non-IME hardware keys on the Java UI thread and removed Android `follow_local_input` main-thread stalls).
  - Fixed glitched in-game Chat `TextBox` typing where cursor clamping on slow worker frames inserted characters backwards (`iggen`/`hsw`).
  - Fixed Play-mode `ScreenGui` topbar overlap, `CoreGui` Escape Menu layering above `PlayerGui`, docked Play-mode `SettingsHub` vertical auto-scaling, and circular pill TopBar/Play buttons.
  - Fixed Play-button ANR with async Play startup, Play-starting progress dialog, and Issue #3 Play crash.
- **Cloud Places, Team Create & Plugins**:
  - Fixed Roblox Cloud / legacy `.rbxlx` place load failures (`Unexpected XML event StartElement(R11)`) via canonical `<CoordinateFrame>` XML normalization.
  - Fixed Team Create unsynchronized errors (`CFrame`, `Skybox`, `Video`, `Tags`, `ImageLabel`/`Content`) and real-time plugin DataModel sync.
- **Lighting, Rendering & Performance (Mali-G52 / Android)**:
  - Fixed Android `SSAO_FAST_APPLY` strength on Mali-G52 Vulkan, guarded `Clouds` when cloud assets are missing, aligned Lighting/PostFX defaults (`BloomEffect`, `DepthOfFieldEffect`, `SunRaysEffect`, `Atmosphere`, `SpotLight`/`SurfaceLight`), added parent-aware **Suggested** items in Explorer `+`, and redirected `Clouds` into `Workspace.Terrain`.
  - Reduced RAM usage (`PATCH_CACHE` optimizations) and removed artificial FPS throttling.
- **Properties & UI**:
  - Fixed ColorSequence/NumberSequence dialog vanishing on tap, `ColorDialog` Hue×Saturation dragging from black, Android property sliders on unset default properties, `UDim`/`UDim2` and `BrickColor` Attributes, and Edit-mode viewport safe-area clipping.
- **Licensing & Docs**:
  - Simplified repository licensing to **MIT-only** (`LICENSE-MIT`) and cleaned up documentation links.
