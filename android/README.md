# PinkBoard for Android

A read-only, native Java client for Android 8.0+ (API 26). Open **Settings**, enter your HTTPS server origin and board token, then tap **Save & Connect**. Use the normal board token, not a report-only token. **Forget** removes the saved connection and clears the view.

While visible, the app loads `GET /v1/tasks` and subscribes to `GET /v1/events`. Snapshots replace the whole list. On interruption it reconnects with backoff; on authorization failure it waits for you to check Settings. The task list stays in memory. After a successful snapshot the app stores the connection encrypted with an Android Keystore key. Backups are disabled.

## Build

Use JDK 17, Android SDK Platform 36 and Build Tools 35.0.0. Set `ANDROID_HOME` to your SDK. From this directory run:

```sh
./gradlew :app:testDebugUnitTest :app:assembleDebug :app:assembleRelease
```

On Windows, use `gradlew.bat`. The checked-in wrapper pins Gradle 8.13. The Android Gradle plugin is 8.13.2. No third-party runtime libraries are required.

- `app/build/outputs/apk/debug/app-debug.apk`: local testing only. For a loopback development server, use `adb reverse tcp:8787 tcp:8787` and `http://127.0.0.1:8787` with a disposable token.
- `app/build/outputs/apk/release/app-release-unsigned.apk`: HTTPS only. Sign with your private release key before distribution. Never commit keys, signing properties or credentials.
