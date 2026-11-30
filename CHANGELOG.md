# Changelog

## v1.0.9-r2 (2026-11-30)

A major stability, input, Animation Editor, and display-ergonomics update over `v1.0.9r1`, packaged as a single signed **Universal Release APK (`arm64-v8a` + `x86_64`)** (`versionCode 16842767`) for seamless in-place upgrades.

### Highlights & Fixes
- **Resilient Asset Downloader (`setup.rbxcdn.com`)**:
  - Removed the 120-second global timeout that aborted large packages (such as `BuiltInPlugins.zip`, Package 13/14) on mobile networks.
  - Added streaming `.part-{pkg}` downloads with HTTP `Range` resume (`206`/`416`/`200`), file-backed ZIP unpacking (eliminating full-ZIP heap buffering), 6-attempt exponential-backoff retries with fresh sockets, and `.studio-partial/.version` pinning so completed packages 1–13/14 are preserved across retries.
- **Roblox Cloud / XML Place Loader (`StartElement(Y)`)**:
  - Replaced `normalize_cframe_xml` with an XML-aware `normalize_roblox_xml` pass normalizing 14 composite Roblox XML types (`CoordinateFrame`, `CFrame`, `OptionalCoordinateFrame`, `Vector3`, `Vector3int16`, `Vector2`, `Vector2int16`, `UDim`, `UDim2`, `Rect2D`, `Ray`, `Color3`, `PhysicalProperties`, `Font`) into canonical child order while preserving `<![CDATA[...]]>`, scripts, and comments untouched.
- **Android Soft Keyboard (IME) Auto-Dismiss Fix**:
  - Fixed the `RustudioActivity.setNativeImeOpen` focus race against `captureView`, eliminated the API 30+ push-vs-poll inset race, added `OPEN_GRACE` (1500 ms), `UNFOCUS_DEBOUNCE` (500 ms), and `RESIZE_GRACE` (350 ms) guards so tapping toolbar/inspector/dialog text inputs keeps the Android keyboard stably open.
- **Color Picker & Modal Touch Isolation**:
  - Unified `rustudio_modal_open` across all pickers and popups (`ColorDialog`, `BrickPopup`, `ColorSequenceDialog`, `NumberSequenceDialog`, `RefPicker`, `InsertPopup`), upgraded backdrops to `Sense::click_and_drag()`, registered draggable picker surfaces in `direct_drag`, and gated 3D viewport gestures/picking on `press_origin()` + `!modal_open`.
- **Viewport Overlay Controls (10-Second Hold-to-Hide & Touch-Origin Filtering)**:
  - Enforced strict `DOWN`-origin filtering on `EditorJoystick` and `ViewSelector` so viewport drags sweeping across controls are completely ignored.
  - Added a reliable 10-second stationary hold-to-hide gesture with a circular progress indicator, persisted visibility in Studio Settings, and 1-tap re-enable in the `View` menu.
- **Animation Editor & Rig Interaction**:
  - Added `AnimationController`, `Animator`, and `Bone` rig detection with priority root resolution and rigid `Weld` filtering.
  - Upgraded 3D viewport rig posing to joint-space gizmos (`Part0.CFrame * C0`) with real-time FK propagation, atomic undo steps, blocked surface-drag detachment, and 3D joint pivot/skeleton overlays.
  - Fixed `Constant` easing + added `CubicV2`, added draggable timeline keyframe retiming, cached Euler slider drag angles to prevent gimbal flips, removed the `1.0s` minimum clip duration floor, and guarded `PublishStatus` against non-Animation uploads.
- **Virtual Mouse Pointer Mode (Unified KBM Pipeline)**:
  - Added a KBM-unified Virtual Mouse Mode with an on-screen pointer, draggable padded touchpad widget (1-finger move, tap LMB, 2-finger scroll, LMB/Drag-Lock/RMB/MMB buttons, quick collapse pill, auto-hide on IME or physical mouse), and full Studio Settings persistence without interfering with direct touch or hardware KBM.
- **Android Display Camera Cutout Support**:
  - Added persistent `Display Cutout` mode in Studio Settings (`Extend & pad UI (Recommended)`, `Avoid cutout (letterbox)`, `Full bleed (ignore cutout)`) backed by Android `WindowInsets` / `DisplayCutout` APIs and instant safe-area inset propagation across landscape rotations.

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
