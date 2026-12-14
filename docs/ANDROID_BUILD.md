# Android build (Google Play)

rContact's Android app is built by GitHub Actions, not on a developer machine.
The job `android` in `.github/workflows/release.yml` produces a **signed
Android App Bundle (`.aab`)** for Google Play plus a universal `.apk`, and
keeps both as a **workflow artifact** (they are not attached to the public
GitHub release).

- Package name / application ID: `io.github.mjoconr.rcontact` (the
  `identifier` in `apps/rcontact-app/src-tauri/tauri.conf.json`; it can never
  change once the app is on Google Play).
- Minimum Android version: API 24 (Android 7.0), set in `bundle.android` in
  `tauri.conf.json`. Target/compile SDK come from the Tauri Android template
  and are printed in the job log.

## Running the build

- **Without a release:** Actions -> **Release** -> **Run workflow**, tick
  **android_only** (leave the tag empty). Only the Android job runs.
- **With a release:** pushing a `v*` tag runs it alongside the desktop and iOS
  jobs. It is not part of the publish chain, so an Android failure never blocks
  a desktop release.

When it finishes, download the artifact `android-<run>-<attempt>` from the
run's summary page. It contains:

- `rContact_<version>_<versionCode>.aab` - upload this to Google Play.
- `rContact_<version>_<versionCode>_universal.apk` - for side-loading/testing.
  It is signed with the upload key, not Google's app signing key, so it can't
  be installed over a Play Store copy (or vice versa).

The job log prints the upload certificate's SHA-256 fingerprint and the
`versionCode` / `versionName` of the build.

## versionCode

Google Play rejects a `versionCode` it has already seen, so CI sets it to
`github.run_number * 100 + github.run_attempt` of the Release workflow (the
same scheme as the iOS build number). Every run and re-run is higher than the
one before. `versionName` is the app version from `tauri.conf.json`.

The committed `bundle.android.versionCode` is `1`, so a local build can never
collide with a CI build. **Only upload CI-built bundles to Google Play.**

## Signing: Play App Signing + an upload key

Google Play App Signing is used: Google holds the key that signs the app
users install, and our key is only the **upload key** that proves an upload
came from us. If the upload key is ever lost or leaked, it can be reset in
Play Console (Setup -> App signing -> request upload key reset); the app
itself keeps its Google-held signing key.

The upload key is a PKCS#12 keystore (RSA 4096, alias `upload`) that is kept
on the maintainer's machine, with its password in the OS keychain. CI gets it
from four repository secrets:

| Secret | Value |
| --- | --- |
| `ANDROID_KEYSTORE_BASE64` | base64 of the `.jks` keystore file |
| `ANDROID_KEYSTORE_PASSWORD` | keystore password |
| `ANDROID_KEY_ALIAS` | `upload` |
| `ANDROID_KEY_PASSWORD` | key password (same as the keystore password for PKCS#12) |

The job fails straight away if any of them is missing.

`src-tauri/gen/android` is **not committed** (like `gen/apple`): CI runs
`tauri android init --ci`, regenerates the launcher icons from
`app-icon.png`, copies `apps/rcontact-app/android/release-signing.gradle` into
the generated project and applies it from `app/build.gradle.kts`. CI writes
`gen/android/keystore.properties` (gitignored) pointing at the decoded
keystore in the runner's temp directory, and deletes both at the end of the
job. Nothing secret is printed to the log.

To create a new upload key (only needed if the old one is reset):

```sh
PASS="$(openssl rand -base64 32 | tr -d '/+=\n')"
keytool -genkeypair -keystore upload.jks -storetype PKCS12 -alias upload \
  -keyalg RSA -keysize 4096 -validity 10000 -dname "CN=<your name>" \
  -storepass "$PASS" -keypass "$PASS"
base64 < upload.jks | gh secret set ANDROID_KEYSTORE_BASE64
printf '%s' "$PASS" | gh secret set ANDROID_KEYSTORE_PASSWORD
printf '%s' "$PASS" | gh secret set ANDROID_KEY_PASSWORD
printf 'upload' | gh secret set ANDROID_KEY_ALIAS
```

## First upload to Google Play

The first bundle has to be uploaded by hand in Play Console (the API can only
upload once the app exists with a release):

1. Play Console -> rContact -> **Test and release -> Testing -> Internal
   testing** -> **Create new release**.
2. Accept **Play App Signing** when asked (Google generates and keeps the app
   signing key).
3. Upload the `.aab` from the workflow artifact, add release notes, save,
   review and roll out to internal testers (add tester email addresses under
   the **Testers** tab).
4. When it looks good, promote the release to **Production** (after the store
   listing, content rating, data safety and privacy policy sections of the
   dashboard are complete).

## Building locally (optional)

Needs JDK 17+, the Android SDK and NDK (`ANDROID_HOME`, `NDK_HOME`) and the
Rust targets `aarch64-linux-android armv7-linux-androideabi i686-linux-android
x86_64-linux-android`:

```sh
cd apps/rcontact-app
npx tauri android init
npx tauri android build --aab   # unsigned unless gen/android/keystore.properties exists
```

## Android limitations (current version)

- **Quick Unlock** (keeping the vault key in the device keystore behind the
  fingerprint/face prompt) is not implemented on Android yet; it reports as
  unavailable. The app PIN and master password work.
- **Voice search** is iPhone-only and reports as unavailable on Android.
- METZ `.MDB` import and encrypted backup export are desktop-only, as on iOS.
- No in-app updater: updates come through Google Play.
