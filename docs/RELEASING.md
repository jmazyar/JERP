# Building and releasing JERP

How the apps are tested, built and published on GitHub's computers. For the
tests themselves, see [Testing](TESTING.md); to build on your own computer,
see [Build from source](DEVELOPMENT.md#build-from-source).

There are two workflows:

- **Check** runs the tests and updates the [wiki](https://github.com/jmazyar/JERP/wiki): the wiki after every documentation change on `main`, the tests when a commit message ends with `[check]` or when you start it.
- **Build / Release** builds and publishes the apps, only when you start it.

## Check: the tests and the wiki

The **Check** workflow runs the [essential tests](TESTING.md) on every pull request and before every build:

- lints;
- engine, scenario, robustness and property tests;
- the company server with several users;
- the real browser;
- load and upgrade tests.

It builds nothing. After a push to `main`:

| What changed | What runs |
|---|---|
| The documentation (README.md, `docs/`) | link check, then the wiki |
| Code, and the latest commit's message ends with `[check]` (e.g. `payroll fixes [check]`) | engine, speed, company server and real browser, side by side |
| Code, without `[check]` at the end | no tests |

The load and upgrade tests run before every build. Start Check under **Actions → Check → Run workflow** to tick what to run: load test, screenshots, soak, benchmark and wiki too. **Screenshots** retakes the guide's pictures, commits those that changed in your name, and updates the wiki. Every **Build / Release** run runs the essential tests beside its builds, on the server image it publishes, and publishes nothing if one fails.

The wiki is written from `docs/` and README.md: write the guides there. Edits made on the wiki itself are lost at the next update.

## <img src="icons/release.svg" width="22"/> Build / Release: publish the release

There is one release, **latest**, and each run replaces it: no version numbers, no version tags, and the files have the same names every time (for example `JERP-windows-x64.msi`), so download links keep working. The app shows the date it was built instead, at the bottom of the menu ("built 2026-12-31"), and so does the server console and `/version`.

1. On GitHub, open **Actions → Build / Release → Run workflow** and pick the branch.
2. Tick the **platforms** to build: Windows, macOS, Linux, Android, iOS, Web, and the company server image.
3. Click **Run workflow**. It tests and builds, then replaces the release, pushes the company server image and updates the web app on GitHub Pages. Then it brings the guides up to date: if the app changed since the guides' pictures were taken, it takes them again and commits those that changed (pull before your next push), and it updates the wiki.

The release page starts with the build date, then lists every download with its size and a direct link. `SHA256SUMS.txt` holds a checksum for each file.

- **From a terminal** with the [GitHub CLI](https://cli.github.com): `gh workflow run release.yml`.
- **Only one of each.** Publishing removes every other release and its tag, the earlier GitHub Pages deployments and the earlier server images, so only the newest of each is left.
- **Safety checks.** Nothing is published unless every test passed and every chosen platform built. The files are uploaded to a draft first; only then does the previous release go and the draft become **latest**, so the downloads are missing only for a moment. If the workflow files on `main` changed after the commit being built, GitHub does not let the run create the tag: the run stops before removing anything, and you start it again from the latest commit.
- **Server image.** It is published as `ghcr.io/<owner>/jerp-server:latest`. A new package starts private: to let others pull it without signing in, make it public under **Packages → jerp-server → Package settings**.
- **Updating installed apps.** The installers keep the same internal version number, and installing a newer build over an older one replaces it. On Android this works only with your own signing key (see below).

## One-time repository setup

| What | Where | Why |
|---|---|---|
| **Actions permissions** | Settings → Actions → General → Workflow permissions → *Read and write* | lets the release job replace the release and its tag, and push the server image |
| **GitHub Pages** | Settings → Pages → Source: *GitHub Actions* | lets the release job publish the web edition |
| `ANDROID_KEYSTORE_BASE64` `ANDROID_KEYSTORE_PASSWORD` `ANDROID_KEY_ALIAS` `ANDROID_KEY_PASSWORD` | Settings → Secrets → Actions | signs the APK with your key. Without them a temporary test key is used: fine for testing, but users cannot update to a later APK signed with a different key |
| `APPLE_DEVELOPMENT_TEAM` (plus a signing certificate) | Settings → Secrets → Actions | needed only for iOS |
| **Wiki** | Settings → Features → tick *Wikis*; then open the **Wiki** tab and save a first page (any text) | lets the **Check** workflow copy the guides there. GitHub creates the wiki only when its first page is saved |

Create an Android key once with:

```bash
keytool -genkeypair -v -keystore release.jks -alias jerp -keyalg RSA -keysize 2048 -validity 10000
base64 -w0 release.jks   # paste the output into ANDROID_KEYSTORE_BASE64
```
