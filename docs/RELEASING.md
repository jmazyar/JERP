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

## <img src="icons/release.svg" width="22"/> Build / Release: publish a release

1. On GitHub, open **Actions → Build / Release → Run workflow** and pick the branch.
2. Fill in the form:

   | Field | What to enter |
   |---|---|
   | **Tag** | The version, e.g. `v1.2.0`. A suffix such as `v1.2.0-beta.1` makes a **pre-release**. Left empty, it takes the next patch after the newest release (v1.2.3 → v1.2.4). |
   | **Platforms** | Tick what to build: Windows, macOS, Linux, Android, iOS, Web, and the company server image. |

3. Click **Run workflow**. It tests, builds and publishes the release with every file, pushes the company server image and updates the web app on GitHub Pages, keeping only that newest deployment of it. Then it brings the guides up to date: if the app changed since the guides' pictures were taken, it takes them again and commits those that changed (pull before your next push), and it updates the wiki.

The release page lists every download with its size and a direct link, then the changes since the last release. `SHA256SUMS.txt` holds a checksum for each file.

- **From a terminal** with the [GitHub CLI](https://cli.github.com): `gh workflow run release.yml -f tag=v1.2.0`.
- **Safety checks.** Before anything is built, the workflow refuses a tag that is already published or a tag on another commit. Nothing is published unless every test passed and every chosen platform built. Publishing tags the commit the run was started on. If an earlier run left an unpublished release for the same tag, it is replaced.
- **Pre-releases** don't become the "latest" release. They don't move the server image's `:latest` tag or update GitHub Pages. The installers and the Android app carry the plain number (1.2.0), because Windows and macOS installers take numbers only; the web app and the server image show the full version (1.2.0-beta.1).
- **Server image.** It is published as `ghcr.io/<owner>/jerp-server:<version>`, and `:latest` for regular releases. A new package starts private: to let others pull it without signing in, make it public under **Packages → jerp-server → Package settings**.

## One-time repository setup

| What | Where | Why |
|---|---|---|
| **Actions permissions** | Settings → Actions → General → Workflow permissions → *Read and write* | lets the release job create tags, releases and the server image |
| **GitHub Pages** | Settings → Pages → Source: *GitHub Actions* | lets the release job publish the web edition |
| `ANDROID_KEYSTORE_BASE64` `ANDROID_KEYSTORE_PASSWORD` `ANDROID_KEY_ALIAS` `ANDROID_KEY_PASSWORD` | Settings → Secrets → Actions | signs the APK with your key. Without them a temporary test key is used: fine for testing, but users cannot update to a later APK signed with a different key |
| `APPLE_DEVELOPMENT_TEAM` (plus a signing certificate) | Settings → Secrets → Actions | needed only for iOS |
| **Wiki** | Settings → Features → tick *Wikis*; then open the **Wiki** tab and save a first page (any text) | lets the **Check** workflow copy the guides there. GitHub creates the wiki only when its first page is saved |

Create an Android key once with:

```bash
keytool -genkeypair -v -keystore release.jks -alias jerp -keyalg RSA -keysize 2048 -validity 10000
base64 -w0 release.jks   # paste the output into ANDROID_KEYSTORE_BASE64
```
