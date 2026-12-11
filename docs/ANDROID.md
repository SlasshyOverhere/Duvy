# Android

Phone-first Tauri build (`app.duvy.desktop`), arm64 primary. Tablet/TV later.
The desktop (Windows) build is unchanged: everything Android-specific is
`cfg(target_os = "android")`-gated or in `src-tauri/gen/android/`.

## Prerequisites

- JDK 17+ (`JAVA_HOME`)
- Android SDK: platform-tools, platforms (37), build-tools
- Android NDK (side-by-side; developed on 27.2)
- Rust targets: `aarch64-linux-android`, `x86_64-linux-android`
  (emulator), `armv7-linux-androideabi`, `i686-linux-android`

```powershell
$env:ANDROID_HOME = "$env:LOCALAPPDATA\Android\Sdk"
$env:NDK_HOME = "$env:ANDROID_HOME\ndk\27.2.12479018"
```

On Windows, `tauri android build` symlinks the Rust `.so` into `jniLibs/`:
enable Developer Mode first (symlink creation needs it), or copy the built
`.so` into `src-tauri/gen/android/app/src/main/jniLibs/<abi>/` yourself and
run `gradlew :app:assemble<Flavor>Debug -x rustBuild<Flavor>Debug`.

## One-time setup per checkout

```powershell
powershell -ExecutionPolicy Bypass -File scripts/fetch-libmpv-android.ps1
```

Fetches the pinned LGPL libmpv builds (arm64-v8a + x86_64) into
`src-tauri/libmpv/android/<abi>/` (link) and `jniLibs/<abi>/` (package).
Not committed, like the Windows DLL.

## Build

```powershell
bun run tauri android build --apk --debug --target aarch64   # debug APK
bun run tauri android build --apk --target aarch64           # release APK
bun run tauri android build --apk --debug --target x86_64    # emulator APK
```

Output: `src-tauri/gen/android/app/build/outputs/apk/universal/{debug,release}/`.

Release APKs are signed with the standard debug keystore
(`~/.android/debug.keystore`, configured in `gen/android/app/build.gradle.kts`)
so they sideload as-is. A Play Store release needs a real upload key and an
AAB (`--aab`) instead.

## How playback works on Android

- Kotlin `SurfaceView` sits behind the transparent WebView in
  `MainActivity.kt`; JNI attach/resize/destroy feed the same `wid` handle the
  desktop player uses (`player.rs` Android section).
- JNI attach also registers the JavaVM/app-context with FFmpeg inside
  libmpv (`av_jni_set_java_vm` via dlsym) and initializes
  rustls-platform-verifier (otherwise every HTTPS call panics).
- mpv options: `vo=gpu,mediacodec_embed`, `gpu-context=android`,
  `hwdec=mediacodec,mediacodec-copy`. The embed fallback only engages where
  GL context creation fails.
- Seek-bar previews run on a headless software decode (`vo=image`, `hwdec=no`).

## Secrets

Android Keystore via `android-native-keyring-store` (SharedPreferences
encrypted by a Keystore key, named store `keyring-default`): the `keyring`
entry points stay identical, the backend just installs that store first
(`secret.rs`). Keystore keys do not survive a device move; expect to re-enter
debrid/Trakt/TMDB keys on a new phone.

## Known gaps

- First-frame rendering is verified on the JNI/surface/demux level in an
  emulator; the emulator's GL/MediaCodec stack cannot complete playback, so
  a real-device check is still owed before calling video "done".
- No touch gestures (double-tap seek, swipe volume), no mobile PiP (PL-23).
- RAR archives are refused on Android (`unrar` does not build under the NDK);
  ZIP/7z/tar work.
- Desktop updater and single-instance are gated out; Android updates are
  store/sideload based.
- Local file pickers return `content://` URIs on Android; local-file playback
  through them is not wired yet (streaming works).
