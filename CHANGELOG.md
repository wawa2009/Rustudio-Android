# Changelog

## v1.0.9-r4 (2026-12-01)

A comprehensive **Properties Panel & Roblox Studio Parity** update over `v1.0.9r3`, fixing `Model.Scale`, `PivotOffset`, `WorldPivot`, `Origin`, Android property sliders, `Attachment`/`Bone` world properties, and compound property editors — packaged as a single signed **Universal Release APK (`arm64-v8a` + `x86_64`)** (`versionCode 16842769`) for seamless in-place upgrades.

### Highlights & Fixes
- **Model Scale & Pivot (`PivotOffset`, `WorldPivot`, `Origin`) Fixes**:
  - **`Model.Scale` Fixed**: Unset `Model.Scale` now defaults to `1.0` (instead of blank/`0`), and editing `Scale` in Properties now performs full Roblox Studio `Model:ScaleTo` scaling in a single atomic undo step — scaling descendant `BasePart` sizes and pivot-relative positions, `PivotOffset`, `Attachment`/`Bone` positions, `Motor6D`/`Weld`/`JointInstance` `C0`/`C1` offsets, `SpecialMesh`/`DataModelMesh` scales and offsets, nested `Model` scales and pivots, constraint lengths/thicknesses, `Humanoid.HipHeight`, `Beam` widths, and `Light.Range`.
  - **`WorldPivot` & `Origin` Precedence**: Unified `Model` `WorldPivot` and `Origin` reads with Roblox Studio's exact precedence (`PrimaryPart.CFrame * PrimaryPart.PivotOffset` -> `WorldPivotData` -> descendant bounding-box center). Editing `WorldPivot` on a `Model` with a `PrimaryPart` now updates `PrimaryPart.PivotOffset` so the viewport pivot moves immediately; editing `Model.Origin` now moves all descendant `BasePart`s (including models outside `Workspace`) with orthonormalized transforms.
  - **`BasePart.PivotOffset` Viewport Gizmo**: Editing `BasePart.PivotOffset` in Properties now immediately moves the viewport gizmo and pivot dot (`gizmo_frame`), and mixed `BasePart` + `Model` multi-selections keep `Origin` visible and editable without double-translating nested parts.
  - **Expandable `Position` & `Orientation` Axes**: Fixed non-functional expand arrows on `CFrame`, `Origin`, `PivotOffset`, `WorldPivot`, and generic `CFrame` rows — clicking now expands `Position` and `Orientation` into editable `X`, `Y`, `Z` rows with per-axis multi-select editing and Properties filter support for `"Position"` and `"Orientation"`.
- **Roblox Studio Properties Parity & Android Sliders**:
  - **Android Property Sliders Restored**: Replaced permanent empty `OnceLock` latching in `member_meta()` and `prop_slider::ranges()` with non-latching retry and added a built-in 39-property Roblox Studio slider fallback table (`Transparency`, `Reflectance`, `Brightness`, `ClockTime`, `ShadowSoftness`, `Volume`, `FieldOfView`, `WalkSpeed`, `JumpPower`, `WaterTransparency`, `GrassLength`, etc.) so sliders always work on Android.
  - **Layout & Read-Only Parity**: Preserved `Tool.Grip` under `Transform`, excluded `Workspace` and `Terrain` from bogus inherited `Transform`/`Pivot` rows, unhid `Model.ModelStreamingMode`, restored composite `Transform`/`Pivot` rows in reflection fallback mode, and enforced `api-dump.json` `Security.Write` read-only flags (e.g., `PartOperation.TriangleCount` read-only while keeping `MeshPart.MeshId`/`MeshContent` and `HttpService.HttpEnabled` editable).
  - **Computed & Derived Properties**: Added live computed reads for `Attachment`/`Bone` (`WorldCFrame`, `WorldAxis`, `WorldSecondaryAxis`, `Axis`, `SecondaryAxis`, `WorldPosition`, `WorldOrientation`, `Bone.TransformedWorldCFrame`) with `Attachment.CFrame` back-solve on edit, plus `BasePart.CenterOfMass`, `Camera.ViewportSize`, `Workspace.Terrain`, real `Variant::Faces` checkboxes for `BasePart.ResizeableFaces`, and expandable read-only `BasePart.CurrentPhysicalProperties` material values.
- **Property Editors, Sync, Attributes & Multi-Select Polish**:
  - Synced `BasePart.BrickColor` and `BasePart.Color` (`Color3uint8`) in both directions, clamped `BasePart.Size` to `[0.001, 2048.0]` and `UIScale.Scale >= 0.0`, added `AcousticAbsorption` (6th field) to `CustomPhysicalProperties`, fixed `Int64` large asset ID parsing precision, and added missing `api-dump.json` type fallbacks (`CFrame`, `OptionalCFrame`, `Faces`, `Axes`, `Vector*int16`, `PhysicalProperties`, `Ray`, `Region3int16`).
  - Added expandable sub-rows for `NumberRange` (`Min`, `Max`), `Rect` (`Min`, `Max`), and `Vector2int16`/`Vector3int16` (`X`, `Y`, `Z`); gated sub-row edits to the value column; fixed upper-row clicks discarding active lower-row edits; preserved unset DOM state on slider/modal Cancel and Undo.
  - Added `NumberRange`, `Rect`, `Font`, and `CFrame` to Attributes (`AttrKind`), placed `Attributes` above `Tags` (matching Studio), made `Tags` collapsible, filtered both `Attributes` and `Tags` by the search box, and added Android IME cursor reveal when adding attributes.

## v1.0.9-r3 (2026-12-01)

A focused hotfix release over `v1.0.9r2` fixing Toolbox/Asset Manager imports, invisible R6 rig rendering, and Playtest fullscreen movement, packaged as a single signed **Universal Release APK (`arm64-v8a` + `x86_64`)** (`versionCode 16842768`) for seamless in-place upgrades.

### Highlights & Fixes
- **Animation Editor & 3D/Toolbox Animation Import Overhaul**:
  - Added full skinned `Bone` rig support (`Bone.Transform` discovery, live preview, keyframing, and reset) in Animation Editor so imported glTF/GLB and FBX skinned characters (such as Granny GLB / Mixamo / Blender rigs) load all joints and play cleanly.
  - Fixed Animation Editor timeline fitting and loop bounds (`sync_timeline_to_clip`) so shorter clips (e.g., 0.6s R6 walk/run cycles) no longer stall at 2.0s; expanded clip discovery to `ReplicatedStorage` and `ServerStorage`, added v2 `RotationCurve` decoding, NaN/degenerate transform guards, Mixamo/Blender bone-name fallback matching, and automatic clip selection on Toolbox Rig+Animation bundles.
  - Fixed glTF/GLB animation import (`parse_gltf_animations`) to import all clips, compute exact rest-pose deltas (`rest_local.inverse() * anim_local`), interpolate multi-channel timestamp unions across `STEP`/`LINEAR`/`CUBICSPLINE`, decode quantized integer accessors and `matrix` rest transforms, and preserve raw bone names on custom skinned rigs (plus FBX custom-rig fallback and bounds clamping).
- **Terrain & Terrain Editor Optimization (Round 2, Zero Feature Loss)**:
  - **CPU & Edit Pipeline**: Tightened `dirty_box` from 27 chunks down to exact dependency bounds (1 chunk for interior brush edits), eliminated per-frame false-positive water remeshes during dry terrain strokes, added chunk-batched `fill_returning_bounds` without full-grid recounts, switched grass generation to zero-allocation stack shuffling + O(blades) region scatter, added thread-local scratch fast path for small brush batches, and added cached AABB-clipped hover raycasts.
  - **GPU, Grass & Mali-G52 Shaders**: Fixed permanent sun-shadow cascade cache busting when grass terrain exists, split dedicated `vs_grass`/`fs_grass` and backface-culled `grass_shadow` + position-only `vs_terrain_solid_shadow` pipelines (cutting varying scalars and removing PBR/derivative overhead from grass fragments), culled underground near-grass and distant sub-texel grass shadows, coalesced contiguous grass draw calls, and enabled incremental chunk-diff `lightgrid` updates on terrain edits.
- **Android SAF (`DocumentsProvider`)**:
  - Added `RustudioDocumentsProvider` (`com.logosforgestudios.rustudio.documents`) exposing Rustudio's App Data (`filesDir`), External Data (`externalFilesDir`), and Cache (`cacheDir`) directly in Android's Files app and SAF-compatible file managers with full browse/read/write/create/rename/copy/move/delete support and canonical-path traversal protection.
- **Discord Rich Presence Reliability**:
  - Fixed random disconnects and permanent drop-outs with indefinite capped exponential-backoff auto-reconnect (`2s..30s`), SDK transition tracking + immediate cached presence re-broadcast on reconnect, 60s periodic presence refresh, proactive token refresh, stalled-connect/zombie-session watchdogs, transient-vs-permanent OAuth error classification, Android background/resume wake, and continuous idle callback scheduling.
- **StarterGui Edit-Viewport Aspect Clamp**:
  - Fixed horizontal `StarterGui` stretching on landscape Android phones when Device Simulator is off and side panels are minimized by clamping extreme ultra-wide (`> 2.0`) and ultra-narrow (`< 0.45`) edit viewports in `Gui::active_screen_rect` while keeping 2D UI Editor selection/handles aligned.
- **Toolbox Animation Import & Completeness**:
  - Fixed missing keyframes when importing animations from Toolbox (`KeyframeSequence` and `CurveAnimation`): added native `CurveAnimation` decoding/evaluation (`Vector3Curve`, `EulerRotationCurve`, `RotationCurve`, `FloatCurve`, `MarkerCurve`), preserved omitted `Pose.Weight` defaults (`1.0`) without letting zero-weight duplicates overwrite active poses, added `Part1.Name` -> `Motor6D.Name` joint alias lookup across Clip Editor and Graph Editor, and auto-inserted Toolbox `Animation` assets into the selected rig's `AnimSaves` with automatic clip selection.
  - Completed Toolbox browsing and interaction parity: added optimistic Vote/Favorite toggling with rollback on error, Creator `"See All"` navigation, Audio `"See All"` filtering, stable swimlane widget IDs, Roblox creator filter on v1 marketplace endpoints, and an always-visible touch details button on Android cards.
- **True Terrain & Terrain Editor Optimization (Zero Feature Loss)**:
  - **Core Voxel Storage, Mesher & Raycast**: Split solid/water `Grid::fill`, replaced per-chunk HashMaps with reusable `ChunkMeshScratch` and `FxHashMap` welding, cached per-chunk solid/water counts and world bounds for O(1) interior-solid and dry-chunk early-outs, added chunk-skipping 3D DDA `raycast_voxel`, and chunk-batched `terrain_region` copy/paste/transform operations.
  - **Sculpting Brushes, Generator & Undo**: Added chunk-batched `Block::read`/`write_diff`, separable 1D box smoothing, generation-stamped visited grids, hoisted column biome noise with streaming `SlabIter` generation, and incremental copy-on-write per-chunk undo snapshots instead of full-world `Voxels` clones.
  - **GPU Renderer, Culling & Mali-G52 Shaders**: Added in-place `VERTEX | COPY_DST` terrain buffer reuse with a bounded buffer pool, front-to-back chunk sorting for Early-Z, grass radius/frustum culling, `fs_terrain` grass early-exit and uniform-corner fetch deduplication, `scene_view_depth` replacing matrix reconstructions in `fs_water` SSR, and faster integer/zero-clone `matpack` mip generation (validated across all WGSL variants via `naga`).
  - **Physics, Player Sync & Luau Terrain API**: Replaced full-world terrain collider rebuilds with incremental parallel per-chunk colliders, skipped empty neighbor chunk uploads, deferred heavy lightgrid rebuilds during active brush drags while keeping 60 FPS remeshing instant, and eliminated read-only `SmoothGrid` dirtying in `world_terrain.rs`.
  - **Terrain Editor UI & Viewport**: Added cached 2-triangle material ball rendering (`MAX_BAKES_PER_FRAME = 2`), `RayDistCache` with bounding-sphere pruning, and skipped redundant part hover/gizmo passes while native Terrain Editor tools own the pointer.
- **Playtest Fullscreen Movement Fix**:
  - Fixed a regression where the `"Opening Play Test…"` modal left `modal_open = true` and stale `mobile_window_rects` active after entering fullscreen Playtest (`play_full_frame`), blocking thumbstick/jump/camera movement until tapping the minimize/window button.
- **Invisible Toolbox Rig & Model Rendering Fixes**:
  - Fixed Toolbox-imported R6 rigs (`CharacterMesh` / `SpecialMesh` parts) rendering completely invisible with only a blue selection outline whenever cloud meshes were pending or unavailable — regular `Part` primitives now keep their visible fallback geometry instead of forcing `alpha = 0`.
  - Fixed `SpecialMesh.MeshType` defaulting to `FileMesh` instead of Roblox's `Head` default.
  - Added `BodyColors` sibling support for R6/R15 character limb coloring and live scene invalidation.
  - Filtered invisible helper parts (`HumanoidRootPart`, `alpha <= 0.001`) out of selection outlines when visible parts are selected alongside them.
- **Toolbox & Asset Manager Import Overhaul**:
  - Added direct `Document::paste_dom_groups` (and `Color3 <-> Color3uint8` serialization coercion) so Toolbox insertions no longer fail with `"Toolbox failed to encode asset"` or sever cross-group `Ref`s during unnecessary binary round-trips.
  - Fixed Android touch drag-and-drop from Toolbox into the 3D viewport cancelling and deleting the asset on finger release (`pointer_hover_pos()` fallback to `pointer_latest_pos()` / last drag position).
  - Fixed scattered/floating placement on multi-service and `Folder`-wrapped Toolbox models (skipping non-Workspace services, `ViewportFrame`/GUI subtrees, and invisible trigger parts in AABB placement; sanitizing stale `WorldPivotData` on nested `Model`s; skipping script subtrees during drag-in).
  - Fixed raw Mesh (`type_id == 4`) and Image (`type_id == 1`) inserts with proper `CFrame`, `Size`, `MeshContent`/`TextureContent`/`AudioContent`/`VideoContent` twins, automatic raw byte sniffing for Asset Manager in-experience meshes/images/audio, and automatic `acquire_free` for free Creator Store assets and fonts.
  - Guarded Toolbox cards and audio rows against accidental double-inserts on touch, kept scripted model thumbnails visible with a corner badge, capped the audio preview cache at 12 tracks (fixing playback-hijack races), set `detailed: true` on `develop` fallbacks, and eliminated 2x duplicate Group Inventory HTTP requests in Asset Manager.
- **3D Model & File Import Polish**:
  - Fixed OBJ and FBX `Import 3D` writing `Color3` instead of `Color3uint8` on `MeshPart.Color`, upgraded FBX bone parenting to topological multi-pass ordering, removed dead duplicate FBX texture registration, fixed `.mesh` format detection, and surfaced real decode errors in `Insert from File`.

## v1.0.9-r2 (2026-12-01)

A major stability, 3D import, memory, UI editor, input, and Roblox Studio parity update over `v1.0.9r1`, packaged as a single signed **Universal Release APK (`arm64-v8a` + `x86_64`)** (`versionCode 16842767`) for seamless in-place upgrades.

### Highlights & Fixes
- **2D UI Viewport Editor Parity & Realistic Device Emulator**:
  - Removed the permanent vertical black line from the edit viewport and replaced it with an opt-in **Device Simulator** (accessible from the top toolbar and `Test > Device Simulator`).
  - Added realistic vector device frames and cutouts in both Portrait and Landscape orientations for **iPhone 15** (Dynamic Island), **Pixel 7** (punch-hole camera), **iPad Pro**, and **Desktop 1080p** (monitor bezel + stand).
  - Upgraded the 2D UI Editor with oriented bounding boxes, 8 rotated handles, lollipop and corner-outside rotation, multi-select group drag, cross-input rotated `AnchorPoint` drag, smart move/resize alignment snap guides, and live `{Scale, Offset}` / rotation / anchor HUD readouts.
- **Complete 3D Model & Studio Asset Importer**:
  - **glTF / GLB**: Fixed Draco primitive decoding with external attribute fallback, normalized integer scaling, per-primitive error resilience, active-scene traversal, `EXT_mesh_gpu_instancing`, `KHR_texture_transform`, `AlphaMode`, emissive/metallic/roughness PBR maps, `blake3` texture deduplication, and 1-channel `GrayImage` MR splits.
  - **FBX**: Separated local vs. geometric transforms, added negative-determinant winding flips, `UpAxis` orientation, `"OP"` PBR map routing, `LayeredTexture` resolution, multi-material splitting, and full skinned Bone rig import (v4 meshes).
  - **OBJ / ZIP / Image / Audio**: Added multi-group OBJ+MTL scene parsing, `.zip` 3D archive extraction, WebP/BMP/TGA texture decoding, magic-byte image normalization, and audio validation.
- **RAM Leak Audit & Playtest Performance**:
  - Fixed retained memory across place switches and Playtest cycles by clearing `GENERATED`, `CONTENT_STATUS`, `PUBLIC_PREFETCH_STATES`, `MeshCache`, `MeshBvh`, `UNION_OFFSET_CACHE`, terrain, sky buffers, and stale pinned textures, plus cleaning Luau `Runtime::drop` thread-locals, `stop_play()` state, and Android JNI local refs/streams.
  - Reused per-frame Playtest scratch buffers, patched restyled parts in-place in `Scene::apply()`, and skipped redundant second `physics.sync` passes.
- **100% Hardened Roblox XML (`.rbxlx` / `.rbxmx`) Loader**:
  - Audited all 28 `rbx_xml 3.0.1` deserializers and hardened `normalize_roblox_xml` to fix `StartElement(Friction)` / `PhysicalProperties` failures, `Content`/`ContentId`, `Font`, `OptionalCoordinateFrame`, all composite/bitflag/sequence/scalar edge cases, unpadded base64, malformed entities, control characters, and strict document structure.
- **Team Create Sync Fixes & Failure Dialog**:
  - Fixed Team Create cold-start stalls, skipped non-replicated twins (`ScreenGui.IgnoreGuiInset`, `Lighting.ClockTime`, `MaterialService.Use2022Materials`), deduplicated benign notices, and added an interactive **Sync Warning** modal (**Continue Anyway** / **Retry** / **Cancel**) with a clickable status bar badge.
- **Toolbox Group Inventory Fix**:
  - Fixed HTTP 404 (*"This asset doesn't exist or was removed."*) on Group Inventory categories (`Group Audio`, `Group Models`, etc.) by routing through `/toolbox-service/v1/creations/group/{g}/{type}`.
- **Modal & Floating Window Touch Isolation**:
  - Unified `is_modal_open` across 25+ previously unguarded modals, moved blocking modal windows onto `Order::Foreground` with `Sense::click_and_drag()` backdrops, and unified viewport overlay/multi-touch/Playtest hit-testing so touches on pickers or floating windows never bleed through to the 3D viewport.
- **Discord Social SDK, Subplace Tabs & Mobile Controls**:
  - Integrated Discord Social SDK OAuth2 PKCE login (`GetCurrentUserV2` username/Account card + Rich Presence) under GPL-3.0-or-later with Discord SDK exception.
  - Added lightweight auto-saving Subplace Tabs, Asset Manager subplace create/edit/dedup, Godot-style mobile Rotate gizmo, Animation Editor joint-space gizmos & live FK, Virtual Mouse Mode, Android Display Camera Cutout support, resilient `.part`/HTTP `Range` asset downloader, IME auto-dismiss fixes, 10-second hold-to-hide viewport controls, Start Page dirty-check fixes, and a 1.5% rare launch splash logo easter egg.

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
