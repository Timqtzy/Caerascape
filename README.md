# Caerascape

Caerascape is a Rust wallpaper manager with independent display playback, playlists and a local folder library.

## Wallpaper folder

Place images and videos in `Pictures\Wallpaper` under your Windows profile or `~/Pictures/Wallpaper` on Linux. Caerascape follows the system Pictures location, including Linux XDG user directories. In **Library**, use **Choose folder** to change the location. **Folder only** is on by default and limits the grid to the selected folder and its subfolders. Turn it off to include built-in wallpapers, imported files and the portable collection. The folder and filter are saved.

The open Library scans every five seconds. **Refresh** rescans immediately. Files stay in place, so moving them can break saved playlists or monitor assignments. Keep **Collection** and **Shared** together inside your wallpaper folder so particle textures load correctly. Choose a wallpaper and display, then press **Apply to display**.

## Settings

Open **Settings → Engine status** for a platform-specific checklist. **Check again** refreshes it after setup or downloads. **Copy report** copies the current results without library paths. On Linux, `./caerascape --engine-status` runs the same checks in the terminal. The checklist reports saved settings and local files. It does not install software or test playback by taking over the desktop.

**Live performance** samples once a second while Engine status is open. Use **Reset measurements** to start a fresh average and peak. Windows Player CPU and RAM measure the tray process, excluding the separate manager. Linux measures the current process. External players and desktop composition are excluded. CPU percentages use total machine capacity. FPS counts frames produced by the internal player per display. Still images and external playback have no FPS reading. GPU load, VRAM and temperature cover the first NVIDIA device through NVML or a supported Linux DRM device. A dash indicates a pending or unavailable sensor.

Open **Settings** at the top right or press **Ctrl+,** while the manager is focused. **OK** saves the global preferences and reloads active players when preferences change. **Cancel** discards the dialog edits. Reset preserves your startup entry, display assignments and playlists.

- **Performance** starts at 15 FPS with scene effects and full texture quality. Low, Medium, High and Ultra set a starting point for those controls. The cap is a target for native playback. Source video frame rates and hardware can limit the actual rate.
- Windows checks the foreground window every 400 ms. Maximized and fullscreen apps pause the affected display by default. Application rules match executable names. Audio rules check other apps on the default multimedia output. Enter comma-separated executable names in the media blocklist to ignore them. Sleep releases native renderers and resumes them from the beginning.
- **General** controls Windows startup, appearance, project audio, video loading and timing. Spectrum controls default to the wallpaper soundtrack. To drive silent scenes from music playing on Windows, enable **Analyze default speaker output**. This uses the system output mix and keeps audio samples in memory.
- Local AVC uses OpenH264 by default. **Use Windows video acceleration** requests Media Foundation when playing from disk. It can use extra memory. RAM caching selects OpenH264. On Windows, loose video files and local item 3839711244 use Media Foundation first, with an AVC fallback for compatible MP4 files. The mpv decoding option applies to Linux.
- Under **General → Advanced**, Windows can pause fully covered displays using a visibility estimate. The optional low VRAM guard needs NVX memory reporting. It pauses below 64 MiB and resumes above 128 MiB.
- Under **Project controls**, supported local properties can be adjusted independently on each screen. Choose **Apply to display** to save them. Available properties vary by project.
- The Windows tray process owns playback, playlists, display recovery and saved assignments. The manager runs in a separate process, started on demand. Closing the manager ends that process and leaves animation time and audio uninterrupted.
- **Plugins** enables built-in modules. Third-party plugins and Chromium developer tools are unavailable.

### Lighting

In **Performance**, scroll to Lighting. To try the effects on flat art or local video, set Shadows and Ambient occlusion to Medium, enable Soft shadows and start with Brightness relief at 30%. Move the light across the image. Volumetric lighting adds shafts using the image highlights. Choose Disabled for the three passes to return to the source look. FXAA is independent.

The GPU uses OpenGL shaders managed by Rust. Depth follows animated meshes and alpha masks, layer order, parallax and Z offsets. Screen-space shadow rays search for blockers and the soft setting widens the filter with separation. Occlusion samples nearby heights. The light shaft pass integrates scattered color and attenuation along projected rays. Flat video and single-layer art have no geometric depth. Brightness relief estimates it, which can produce false edges. Override disabled casters ignores authored shadow exclusions. These controls are artistic additions for the native local renderer. They cannot reconstruct original 3D geometry or hidden surfaces. Media Foundation imports, external mpv, imported images and legacy packages bypass these passes.

### Windows personalization

Under General, choose the source monitor for Windows color, wallpaper or lock screen changes. Apply a native wallpaper there. Sync uses a still from the first rendered frame after start or reload, including alignment, filters and mirroring. Windows keeps these changes and local PNGs remain in the Caerascape data folder after disabling sync. The lock screen is public before sign-in. Windows policies can prevent changes. The slideshow guard skips active slideshows and reports this in the manager. The color setting changes the desktop background color. Use the Windows accent link for Start and taskbar colors.

Icon opacity and Windows client-area animation changes last until reset or normal exit. Disabling Windows animations is system-wide and may affect more than slideshow fades. Windows controls whether to grant a restart request after a crash.

Optional speaker analysis for reactive scenes processes other applications' output locally in memory. It never opens a microphone or saves audio. Device reload follows the default multimedia endpoint. The media blocklist affects the playback pause rule only. Playback logging is capped near 1 MiB in playback.log in the app data folder.

In Library, adjust playback settings and click **Apply to display**. Scheme color fills the margins in Fit mode. Presets store Caerascape settings as JSON. Playlists save local file paths and the interval. Loading a playlist replaces the selected display’s queue when playable entries are found. External players have fewer filter options.

## Native playback

Use the **Caerascape-Native** build and keep its Collection and Shared folders together under Pictures/Wallpaper. It runs locally without Wallpaper Engine, Node.js, a browser or a JavaScript runtime. Keep these personal local copies private.

- The private Shared folder contains 25 local texture dependencies for light beams, water, noise, sprites and other effects. The player reads them directly from this folder. Fire, smoke and bubbles animate from their sprite sheets. Moving or renaming Shared makes some effects fall back to generated textures.
- Ten scenes use the original layers, masks, puppet meshes, animation tracks and adapted GLSL shaders. Each display uses a dedicated OpenGL context. Particle emitters use project settings for timing, motion, size, color, turbulence, fading, trails and refraction.
- Blue Archive loads its 4K atlas and binary Spine 4.2 skeleton. Let the intro finish. Click the dialogue area about 59% across and 79% down the frame, drag across the head area or hold elsewhere to trigger gaze tracking. The native player maps the original dialogue events to the included Ogg files. The original download lacks the intro clip CH0295_memoriallobby_0.ogg. See Spine-LICENSE.txt for the terms of the included Spine runtime, including Spine Editor licensing requirements.
- Violet Evergarden (3148465307) is a video wallpaper. Its original H.264 MP4 repeats as authored. Caerascape uses the local video decoder selected above. The moon wallpaper (3839711244) also ships as an original MP4. It uses a 3:2 frame. Choose Cover to crop or Fit to retain the full frame.
- Audio uses Symphonia and WinMM or PulseAudio. The sound control is per display. Visualizers analyze the project soundtrack. On Windows the optional WASAPI source uses the default speaker mix only for scenes with active audio shaders or scripts. The clock version of Shorekeeper has no soundtrack. Use **Analyze default speaker output** and play music to drive its ring. The reactive analysis uses separate left and right spectra. If the endpoint is unavailable at startup Caerascape falls back to the project audio. Linux uses the project audio.

### Additional local projects

- Femme Soul uses the native scene renderer and live clock. The media widget does not show system track metadata.
- Subaru × Supra uses its original coastal shader, animated motion maps, clock and 56 audio levels. At full quality, its two 6396 × 7560 motion maps alone use about 369 MiB of RGBA storage. With post-processing enabled, choose **Settings → Performance → Texture resolution → Up to 2048 px** to reduce those two maps to about 27 MiB combined. Smaller maps can soften details and change the motion. The FPS cap controls how often the renderer draws and sends frames to the desktop.
- Drunken Goddess Reflux runs the original director script with 45 animated sequences. Choose Comic or Bar in Project controls. Try tapping the character, glasses or illuminated keys. Hand gestures depend on the current dance state. Some effects and sound cues differ. Gallery, disco, custom art and DJ controls are unavailable.
- Pukey Goddess Shot Trick Interactive uses a native sticker stage. Click a sticker to change it, drag to reposition, or use the bottom arrows for the center sticker. Select a dot for direct access to any of the 20 clips. The original Meter, Tempo and Score scripts control the playback clock when music is detected. The full browser dashboard and custom pack features are unavailable.

New projects may need separate conversion.

## Compatibility

Prepared scenes use a 16:9 canvas sized for each display and its Cover or Fit mode, up to 8192 × 4608. The playback FPS setting controls the frame cap. The live manager preview uses a separate 800 × 450 thumbnail. Higher resolutions and magnified layers use more GPU memory. In AbyssGaming, the Rain and Screen droplets controls are independent. Both default to off. Use a desktop OpenGL 3.3 driver. Windows and X11 accept desktop pointer input. The active preview also accepts input on Wayland. Linux needs EGL 1.5, libpulse-simple.so.0 for sound and the output helpers below.

This is a collection-specific implementation. Rust implements selected script behaviors, including clocks, a movable weekday group, click fades, pointer motion and audio-driven effects. The prepared interactive projects use QuickJS through rquickjs with a separate memory limit and execution timeout per runtime. They have no browser, Node.js, file API or module loader. Only use trusted project folders. General web projects, arbitrary SceneScript APIs and local executables are unsupported. Missing shared engine assets use generated particle sprites and procedural textures. Noise, blending, lighting, particle dynamics, some animations, font layout, timing and interactions can differ from Wallpaper Engine. New project revisions may need additional support. The Linux executable is cross-compiled and has not been playback-tested on Linux.

## Start

- **Windows x64** — Run `caerascape.exe` in a normal Windows Explorer session. Imported videos play through Windows Media Foundation. No mpv installation is needed. Supported containers include MP4, MOV, M4V, MKV, WebM, AVI, WMV, ASF, MPEG, transport streams and 3GP. Playback depends on installed video codecs and the audio decoder. Image imports also accept animated PNG and WebP, TIFF, TGA, ICO, PNM, HDR and DDS.
- **Linux x86-64** — Use a desktop with OpenGL, libxkbcommon and the appropriate X11 or Wayland libraries. Run `chmod +x caerascape && ./caerascape` in the folder containing the Linux binary. Install the playback helper below first.

| Linux session | Required playback software |
| --- | --- |
| GNOME Shell 51 on Wayland | Bundled Caerascape Desktop extension and GJS. Video files also use FFmpeg. |
| X11 | [xwinwrap](https://github.com/mmhobi7/xwinwrap) and [mpv](https://mpv.io/installation/) on PATH |
| wlroots Wayland, including Sway | [mpvpaper](https://github.com/GhostNaN/mpvpaper) with libmpv |

**GNOME 51 setup** — On GNOME Wayland, **Apply to display** automatically installs and enables the bundled extension for your user account when necessary. If GNOME needs a fresh login, Caerascape saves your selection. Sign out and back in once and reopen Caerascape to start playback automatically. **Cancel pending wallpaper** clears the saved request. You can also run `./caerascape --setup-gnome` to prepare the extension separately. Enable **Start at sign-in** to keep playing after closing the manager. The live wallpaper also appears in Activities and during workspace switches. Stop playback to reveal the previous desktop. Disable **Caerascape Desktop** in GNOME Extensions to turn the integration off. This experimental backend mirrors one 1920 × 1080 stream on all monitors. A running version 1 extension stays at 1600 × 900 until the next login. Videos play silently. For an immediate static background, **Set still wallpaper** saves the first frame and changes the GNOME light and dark backgrounds without requiring the extension.

Other Wayland sessions use mpvpaper. KDE Wayland is outside the supported target. Other wallpaper managers or desktop icon windows can obscure live backgrounds. Close competing wallpaper players before applying. The Linux file dialog uses the desktop portal. Drag and drop is also supported.

## Displays and playlists

Select a screen in the right panel before applying a wallpaper. Each screen has its own settings, saved choice, playlist and timer. Applying or stopping one screen leaves the others running.

### Linux startup

Enable **Settings → General → Start at sign-in** and click **OK**. After graphical login, Caerascape restores the last wallpaper applied to each display without opening a window. The background player waits for the GNOME extension if needed. Opening the manager takes over playback. Closing it resumes background playback while this option is enabled. **Stop** clears the saved wallpaper for that display.

In 64-bit PowerShell, run `./Measure-Caerascape.ps1 -Seconds 120 -Interval 1 -Breakdown` to sample the Windows tray. Resident MB includes shared pages. Private commit includes memory that may be outside RAM. The sampled peak can miss short spikes. The optional final snapshot lists the largest resident modules and groups other pages together. These ranges overlap with the private and shared memory figures.

To measure Linux playback with the manager closed, run `python3 Measure-Caerascape.py` from the source directory. It reads the running background process for five seconds without changing playback. CPU is shown both as a share of the whole machine and with one logical CPU equal to 100%. VmRSS counts all resident pages and PSS divides shared pages among processes. Busy llvmpipe threads indicate CPU rendering. Linux checks direct EGL devices if the default display fails or uses a software renderer. The player keeps software playback available when no hardware device works. Setting `LIBGL_ALWAYS_SOFTWARE=1` skips the direct GPU search. Check **Scene renderer** in `./target/release/caerascape --engine-status` from the same desktop session for the OpenGL driver used by a new context.

The per-user autostart entry points to the current executable. If you move it, run `./caerascape --enable-autostart` from the new location. Use `./caerascape --disable-autostart` to remove the entry. The `--background` option starts the player without a window.

### Windows GPU presentation

The Windows player can render the 14 prepared local projects through Direct3D 11 and DirectComposition. Scenes use the same layer graph, animation timing, particle simulation, audio input and scripts as the OpenGL renderer. The GPU renders textured meshes and effect passes and composites the full-resolution desktop. The prepared Reflux panels can also use the dedicated BC3 sprite path. For the two collection videos, Media Foundation supplies NV12 surfaces to a Direct3D video processor. This keeps decoded frames off the CPU during normal background playback. Manager previews and personalization snapshots can still request readback.

The player can fall back to OpenGL or bitmap presentation for mismatched canvases, unsupported settings, missing shaders and device failures. This preserves playback when a driver does not support the direct path. Set `CAERASCAPE_GL=1` before starting the tray to compare renderers. Linux continues to use OpenGL.

#### Build a private Windows shader pack

Use the native Windows Rust toolchain with the prepared collection in Pictures/Wallpaper, Python 3, glslang and SPIRV-Cross. The developer script looks on PATH and in the local Khronos build directories under `target/khronos`. The conversion was tested with the Vulkan SDK 1.4.321.0 versions. Run from the repository root in PowerShell.

```powershell
./tools/Build-Direct3D.ps1 -RefreshShaders
```

This exports the linked GLSL pairs during the local collection tests, converts them to Shader Model 5 bytecode, and builds and validates the Windows executable. Generated shaders remain under `target` and are embedded only for builds using `CAERASCAPE_DX_PACK`. Keep these private builds local. Rebuild after changing the Rust toolchain, shader sources or scene combinations. Omit `-RefreshShaders` to reuse the prepared pack. Without a pack, ordinary Cargo builds retain the compatibility renderer, the dedicated sprite path and native Windows video. No external shader tools or Python are required for playback.

For an isolated stress run, set `CAERASCAPE_DX_PACK` to the absolute path of `target/dx11`, `CAERASCAPE_AUDIT_ID` to one project ID, `CAERASCAPE_FRAME_CACHE` to 1 and `CAERASCAPE_SOAK` to a frame count. Run `cargo test --release --locked d3d_collection -- --ignored --nocapture`. The test plays a simulated 15 fps timeline without a frame timer. It reports total resident memory, peak working set, private commit and CPU time normalized to playback duration. Use the tray sampler for actual wall-clock CPU and private resident memory. GPU allocations, including shared system memory on integrated GPUs, are separate from these process counters.

To diagnose driver issues, quit from the tray and set `CAERASCAPE_GDI=1` before launching to use the bitmap presenter. Use `CAERASCAPE_DCOMP=1` instead to try DirectComposition first. Leave both variables unset for automatic selection.

### Texture and shader memory

The player uploads large, non-interlaced RGBA8 PNGs in 64-row strips at full resolution. OpenGL masks and images that need rescaling keep the existing conversion path. The preparation tool also saves eligible single-image BC3 textures from the original local TEX files alongside the PNGs. A matching `.bc3` file lets a compatible GPU sample the original compressed blocks without a new lossy encoding. The renderer checks the dimensions and a checksum covering both files. An edited PNG, missing companion, incompatible driver or invalid checksum falls back to the PNG. GPU and software BC3 interpolation can round slightly differently.

To verify an existing prepared collection, point `CAERASCAPE_BC3_PACKAGE` to an original `<project ID>/scene.pkg` and run `cargo test --release --locked verify_original_blocks -- --ignored --nocapture`. By default this checks files only. Set `CAERASCAPE_WRITE_BC3=1` for that invocation to add missing companions for matching PNGs. The 39 matching textures in Drunken Goddess Reflux use about 76 MB of additional disk space. The companion files are optional and can be removed while the app is closed.

On Windows, supported drivers can reuse the built-in sprite shader from `%LOCALAPPDATA%\Caerascape\sprite-v1.bin`. The player recompiles it when the source or driver changes. The 800 x 450 manager preview target is released when preview requests expire. The renderer keeps the full-resolution desktop output active.

### Windows animation cache

For supported multi-page BC3 animations, Windows copies each frame's original compressed blocks into a separate lossless LZ4 record. After the first use, the renderer reads the selected frame from disk and reuses matching GPU textures. The body and overlays share a compressed input buffer. Direct3D decodes the cached blocks in bands of up to 64 KiB, writing them straight to the mapped GPU texture without a full-size intermediate frame. Repeated actions reuse their file offsets instead of reading the entire source TEX again. The first run can take longer and use more memory while building records. Original TEX files remain unchanged.

The cache lives in `%LOCALAPPDATA%\Caerascape\bc3-v2`. Drunken Goddess Reflux uses about 183 MB of disk space with all 49 sequences cached. To reclaim the space, quit Caerascape and remove only that cache folder. The player rebuilds entries as needed. Old entries from modified assets can remain until cleared. Earlier `bc3-v1` caches are left untouched and can be removed separately while the player is closed.

### Windows tray and startup

Right-click the Caerascape notification icon and check **Start with Windows** to launch in the tray at sign-in for the current user. Windows may place the icon under the hidden-icons arrow. Keep the executable in the same folder or enable startup again from the new location.

Click the icon or launch caerascape.exe to reopen the manager. X closes the manager while playback continues. **Quit Caerascape** exits the app and preserves the saved monitor assignments. **Stop** clears the selected display's assignment. Use **Apply to display** to save a wallpaper and its playback settings. Browsing and unapplied edits leave the saved assignment unchanged. Windows reloads each connected display's saved wallpaper when Caerascape opens. The most recently played playlist item resumes as an individual wallpaper.

The Windows sign-in command uses `--tray`. Caerascape checks the monitor layout every five seconds and when Windows reports a display change. Unplugging a monitor preserves its last applied wallpaper. Reconnecting it restores that wallpaper. Screens whose location and size stay the same keep playing. Wake and Explorer restart notifications rebuild the wallpaper windows. With **Retry failed wallpaper startup** enabled, a failed player retries after 3, 6, 12, 24 and 48 seconds, then once a minute.

Monitor assignments use Windows device interface paths when available. If Windows assigns a different path after a port or driver change, select the new display and apply its wallpaper once.

On Windows, the selector lists Explorer monitors from left to right. On X11 install `xrandr` for output detection. On wlroots Wayland install `wlr-randr` with JSON support or use `swaymsg`. If detection fails, the selector falls back to **All displays**.

## Local packages

**Optional storage compression on Linux**

Under **Settings → General → Storage**, enable **Enable lossless local storage optimizer** and click **OK**. Select a local scene and click **Optimize storage**. The switch starts off and only shows the button. Turning it off hides the button and leaves existing compression in place.

The optimizer runs Btrfs Zstd compression on the selected `.pkg` in the background. It needs a writable Btrfs filesystem and `btrfs-progs`. File contents, image quality, and the reported file length stay the same. Physical savings vary. Avoid using it on shared copies or snapshots because rewriting shared blocks can increase disk usage.

Compatibility varies for other packages. The live player uses prepared project folders marked with live.caerascape. Shiokaze packages use their embedded OpenGL effect and raw texture atlases directly when **Settings → Performance → Post-processing** is enabled. Other loose PKG imports use a simpler renderer.

On Linux, the Rust scene renderer feeds frames to the bundled GNOME 51 extension, mpv through xwinwrap on X11 or mpvpaper on wlroots Wayland.

## Library

1. Select a scene or choose **Open wallpaper**. Supported extensions include PKG, GIF, JPEG, JPG, PNG, BMP, WebP, MP4, MKV, WebM and MOV. Videos have a placeholder in the library and play silently on the desktop. WebP preview is static.
2. Set playback speed, Cover or Fit, and Mirror. Select **Apply to display** to send these settings to the desktop. The preview is independent of the running wallpaper until you apply again.
3. For automatic rotation, choose **Add to playlist** on each item in order. Open **Playlist**, set the minutes per wallpaper and choose **Play**. The timer is managed by the UI and may pause when the desktop suspends minimized apps.
4. Use **Stop** to remove the selected wallpaper layer. On Windows, use **Quit Caerascape** from the tray to exit. The saved system background is left in place. Reapply after display layout changes or Explorer restarts.



## Storage and limits

The library stores file paths and per-display playback controls. Removing an import keeps the original file. Keep imported files in their original locations. Settings and six generated 640 × 360 looping pixel-art scenes live in `%LOCALAPPDATA%\Caerascape` on Windows or `$XDG_DATA_HOME/Caerascape` (default `~/.local/share/Caerascape`) on Linux. The app decodes GIFs into memory and limits each clip to 384 MiB of decoded pixel data. Use video for longer animations.

## Build locally

Use current stable Rust with Cargo. Windows needs the MSVC C++ build tools and Windows SDK. On Debian or Ubuntu, install build dependencies with `sudo apt install build-essential pkg-config libwayland-dev libxkbcommon-dev libgl1-mesa-dev`.

```sh
cargo test --locked
cargo build --release --locked
```

The native binary is in `target/release`. The build script generates the six GIFs and embeds them into the executable. To check the hidden host on a Windows machine with Explorer running, run `cargo test --locked explorer_host_lifecycle -- --ignored`. This creates a hidden child window and verifies its removal.

Windows playback relies on the undocumented [Explorer wallpaper window arrangement](https://github.com/manndevani/LiveWallpaper/blob/main/docs/FINDINGS.md). Shell updates can change it. For a manual smoke test, apply Quiet tide, verify the ripples move behind clickable icons, minimize the manager, restore it, then click Stop and verify the original background returns.

## Native development

The Rust renderer is in src/native. Legacy scripts under runtime are historical reference files. Cargo does not build or launch them. The native build also needs a C++ toolchain for OpenH264. Put NASM on PATH before compiling openh264-sys2 for optimized x86-64 decoding. A previously cached build without NASM needs a rebuild of that dependency. The packaged executables need no assembler at runtime. Place the prepared Collection and Shared folders in your wallpaper directory. The private assets are excluded from Git.

### Playback diagnostics

With the private collection installed, `cargo test --release --locked native::comparison_samples -- --ignored --nocapture` renders all 14 projects at 15 simulated FPS and saves frames at 5.47 and 13.33 seconds. It analyzes bundled music locally with sound output muted. The `reactive_frames` test uses synthetic stereo levels for controlled silence and signal comparisons.

On Windows, set `$env:CAERASCAPE_DUAL_SECONDS=60` and run `cargo test --release --locked native::two_displays -- --ignored --nocapture` to exercise Violet Evergarden and Akali V1 together. Clear the variable with `Remove-Item Env:CAERASCAPE_DUAL_SECONDS`. This muted test runs two independent renderer threads at 15 FPS offscreen. It excludes the desktop host, manager and audio output.

For normal tray playback, measure after both displays have started and keep the same applications visible on each display. Maximized and fullscreen windows can pause individual wallpapers. The manager, hardware decoder, GIFs, texture choices, and wallpaper projects all affect memory. The working set includes shared pages. Private committed bytes can include driver allocations that are currently outside physical RAM.

Windows GPU desktop presentation avoids a full-frame CPU copy. The bitmap fallback stages completed OpenGL frames in a reusable transfer buffer. Color filters, Windows snapshots and Linux output can request top-down copies. On compatible x86-64 processors the AVC player uses AVX2 for direct BGRA conversion. Other systems use the portable conversion path. OpenH264 retains its decoder across eligible closed video loops. The identical_loops test compares the displayed video samples across three cycles. The resident_memory test reports allocations while opening, playing and dropping the two projects used for Windows diagnostics. Set CAERASCAPE_TEST_MF=1 for that test to request the optional Media Foundation path.

For a Windows memory stress test of the prepared Drunken Goddess Reflux project, set `CAERASCAPE_FRAME_CACHE=1` and `CAERASCAPE_PROFILE_FRAMES=6000`, then run `cargo test --release --locked scene_residency -- --ignored --nocapture`. This exercises simulated clicks and audio on an offscreen GPU context and reports resident, peak and private memory. For Direct3D use `cargo test --release --locked sprite_memory -- --ignored --nocapture` with the same environment. Run `cargo test --release --locked sprite_pixels -- --ignored --nocapture` to compare synchronized frames against OpenGL and check preview orientation. Measure the tray separately with the manager closed, since the test process uses a different window and audio setup.

To measure a single private project from the Windows source tree, set `$env:CAERASCAPE_AUDIT_ID` in PowerShell to its ten-digit project ID. Run `cargo test --release --locked native::playback_audit -- --ignored --nocapture` and clear the variable with `Remove-Item Env:CAERASCAPE_AUDIT_ID`. Each invocation opens a fresh renderer, advances 180 frames at 15 simulated FPS, saves the last frame in target and reports process CPU milliseconds per frame and average memory over the final 150 frames. The run uses synthetic audio levels and pointer movement for scenes. It checks for movement and verifies that the scene texture pool stays the same size over the final 90 frames. This short check cannot exclude longer-term leaks. The texture pool measurement covers cached textures in the seven scene projects. It excludes driver overhead and the screen target. The video and Spine tests report zero for this metric because they skip that measurement.

On Windows with Explorer running and the personal collection in Pictures/Wallpaper/Collection or Caerascape-Native/Collection, run the checks below. They exercise the desktop host, independent windows, native shader compilation, frame changes, Spine dialogue and audio decoding with sound output muted. The visible desktop test briefly shows two 9 by 9 pixel patches behind the icons and needs a strip of desktop visible on each monitor.

```sh
cargo test --release --locked -- --include-ignored --skip prepare_live --test-threads=1
```

The separate prepare_live test regenerates decoded scene resources from the seven original scene.pkg archives and overwrites those generated resources. The native bundles already include them.
