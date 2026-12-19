# Production Deployment Runbook

This runbook walks through deploying Velocidrone Sim Cup to a dedicated **Firebase Hosting** + **Realtime Database (RTDB)** project using keyless **GitHub Actions OIDC** authentication (Google Cloud Workload Identity Federation).

All configuration, workflows, and hosting settings are generic and reusable by any racing community. Replace the placeholders below with your own values:

| Placeholder | Example | Description |
| :--- | :--- | :--- |
| `<PROJECT_ID>` | `my-simcup-prod` | Globally unique Firebase / GCP project ID |
| `<PROJECT_NUMBER>` | `123456789012` | Numeric GCP project number |
| `<OWNER>/<REPO>` | `my-org/velocidrone-sim-cup` | GitHub repository slug |
| `<RTDB_REGION>` | `europe-west1` | Realtime Database region closest to your pilots |
| `simcup.example.org` | `simcup.myclub.org` | Custom subdomain served by Firebase Hosting |

---

## Architecture Overview

- **Dedicated Firebase Project:** Isolates Firebase Hosting, RTDB security rules (`database.rules.json`), IAM permissions, quotas, and billing from any parent organization website.
- **Zero Long-Lived Secrets:** GitHub Actions authenticates with Google Cloud via **Workload Identity Federation (OIDC)** (`google-github-actions/auth@v2`). No `FIREBASE_TOKEN` or service account JSON keys are stored in GitHub.
- **Safe Local Defaults:** `.firebaserc` intentionally stays pointed at `demo-velocidrone-sim-cup` so local `firebase emulators:start` runs offline without credentials or accidental production deploys. CI always passes `--project "${{ vars.FIREBASE_PROJECT_ID }}"` explicitly.
- **Public Read / Auth Write RTDB Rules:** `database.rules.json` denies root `.read`/`.write`, exposes public read-only access on `/live` and `/cups`, and restricts writes to authenticated sessions (`auth != null`).
- **Clean Production Builds:** The deploy workflow builds `web/` with `VITE_DISABLE_STATIC_CUP_DATA=true`, excluding local demo datasets under `data/cups/` from the production bundle.

---

## Step 1: Create Firebase Project & Enable Services

1. Open the [Firebase Console](https://console.firebase.google.com/) and create a new project (`<PROJECT_ID>`). Google Analytics is optional.
2. Note your **Project ID** (`<PROJECT_ID>`) and **Project Number** (`<PROJECT_NUMBER>`) under **Project Settings → General**.
3. Enable **Firebase Hosting** from the **Build → Hosting** page (click **Get started** once; deployment happens via GitHub Actions).
4. Create the **Realtime Database** from **Build → Realtime Database**:
   - Choose the region closest to your pilots and broadcasters (for example, `europe-west1` for Europe, `us-central1` for North America, or `asia-southeast1` for Southeast Asia).
   - Start in **locked mode** — CI will immediately replace the rules with `database.rules.json` on first deploy.
   - Note the generated database URL:
     - Regional databases: `https://<PROJECT_ID>-default-rtdb.<RTDB_REGION>.firebasedatabase.app`
     - `us-central1`: `https://<PROJECT_ID>-default-rtdb.firebaseio.com`
5. Enable the required Google Cloud APIs using `gcloud`:

```bash
gcloud config set project "<PROJECT_ID>"

gcloud services enable \
  firebase.googleapis.com \
  firebasehosting.googleapis.com \
  firebasedatabase.googleapis.com \
  firebaserules.googleapis.com \
  iamcredentials.googleapis.com
```

---

## Step 2: Configure Workload Identity Federation (OIDC)

Run the following `gcloud` commands to let GitHub Actions deploy as a least-privilege service account without static keys. Replace `<PROJECT_ID>`, `<PROJECT_NUMBER>`, and `<OWNER>/<REPO>` first.

### 2.1 Create the Workload Identity Pool & GitHub OIDC Provider

```bash
gcloud iam workload-identity-pools create "github-pool" \
  --project="<PROJECT_ID>" \
  --location="global" \
  --display-name="GitHub Actions Pool"

gcloud iam workload-identity-pools providers create-oidc "github-provider" \
  --project="<PROJECT_ID>" \
  --location="global" \
  --workload-identity-pool="github-pool" \
  --display-name="GitHub Actions OIDC" \
  --issuer-uri="https://token.actions.githubusercontent.com" \
  --attribute-mapping="google.subject=assertion.sub,attribute.actor=assertion.actor,attribute.repository=assertion.repository,attribute.ref=assertion.ref" \
  --attribute-condition="assertion.repository=='<OWNER>/<REPO>'"
```

> **Optional hardening:** To restrict token exchange strictly to pushes/dispatches on `main`, append `&& assertion.ref=='refs/heads/main'` to `--attribute-condition`:
>
> ```text
> assertion.repository=='<OWNER>/<REPO>' && assertion.ref=='refs/heads/main'
> ```

Retrieve the full provider resource name (used as `GCP_WORKLOAD_IDENTITY_PROVIDER` in Step 3):

```bash
gcloud iam workload-identity-pools providers describe "github-provider" \
  --project="<PROJECT_ID>" \
  --location="global" \
  --workload-identity-pool="github-pool" \
  --format="value(name)"
```

Expected format:

```text
projects/<PROJECT_NUMBER>/locations/global/workloadIdentityPools/github-pool/providers/github-provider
```

### 2.2 Create the Least-Privilege Deploy Service Account

```bash
gcloud iam service-accounts create "github-firebase-deploy" \
  --project="<PROJECT_ID>" \
  --display-name="GitHub Actions Firebase Deploy"
```

Grant the minimum IAM roles required by `firebase-tools deploy --only hosting,database`:

```bash
for ROLE in \
  roles/firebasehosting.admin \
  roles/firebasedatabase.admin \
  roles/firebaserules.admin \
  roles/serviceusage.apiKeysViewer \
  roles/serviceusage.serviceUsageConsumer
do
  gcloud projects add-iam-policy-binding "<PROJECT_ID>" \
    --member="serviceAccount:github-firebase-deploy@<PROJECT_ID>.iam.gserviceaccount.com" \
    --role="${ROLE}"
done
```

### 2.3 Bind the GitHub Repository to the Service Account

Allow only tokens minted for `<OWNER>/<REPO>` via `github-pool` to impersonate `github-firebase-deploy`:

```bash
gcloud iam service-accounts add-iam-policy-binding \
  "github-firebase-deploy@<PROJECT_ID>.iam.gserviceaccount.com" \
  --project="<PROJECT_ID>" \
  --role="roles/iam.workloadIdentityUser" \
  --member="principalSet://iam.googleapis.com/projects/<PROJECT_NUMBER>/locations/global/workloadIdentityPools/github-pool/attribute.repository/<OWNER>/<REPO>"
```

---

## Step 3: Configure GitHub Environment Variables

In your GitHub repository, go to **Settings → Environments**, create an environment named `production` (matching `.github/workflows/firebase-deploy.yml`), and add the following **Environment variables** (or **Repository variables** if you prefer not to scope them to the environment):

| Variable | Required | Value |
| :--- | :---: | :--- |
| `FIREBASE_PROJECT_ID` | Yes | `<PROJECT_ID>` |
| `GCP_WORKLOAD_IDENTITY_PROVIDER` | Yes | `projects/<PROJECT_NUMBER>/locations/global/workloadIdentityPools/github-pool/providers/github-provider` |
| `GCP_SERVICE_ACCOUNT` | Yes | `github-firebase-deploy@<PROJECT_ID>.iam.gserviceaccount.com` |
| `VITE_FIREBASE_RTDB_URL` | No | Explicit RTDB URL override (e.g. `https://<PROJECT_ID>-default-rtdb.<RTDB_REGION>.firebasedatabase.app`) |

Notes:
- **Automatic RTDB discovery:** When `VITE_FIREBASE_RTDB_URL` is left unset, the web UI reads Firebase Hosting's reserved `/__/firebase/init.json` endpoint at runtime and auto-discovers the project's default Realtime Database URL, including regional `*.firebasedatabase.app` URLs. Only set `VITE_FIREBASE_RTDB_URL` if you need to target a non-default database instance.
- **Deployment URL link (optional):** In **Settings → Environments → production**, you can optionally configure a **Deployment URL** (e.g., `https://simcup.example.org`) so GitHub Actions displays a clickable environment link on completed deploy runs.
- **Required reviewers (optional):** You can enable environment protection rules (such as required reviewers) on `production` to gate production releases.

---

## Step 4: Trigger First Deployment & Verify

The workflow `.github/workflows/firebase-deploy.yml` runs automatically on pushes to `main` touching `web/**`, `firebase.json`, `database.rules.json`, or the workflow file itself, and can also be started manually.

1. Open **Actions → Deploy Firebase Production → Run workflow** (branch `main`).
2. Confirm the workflow succeeds. During the build step, CI sets `VITE_DISABLE_STATIC_CUP_DATA=true` so demo data under `data/cups/` is excluded from `web/dist`.
3. Verify the deployed endpoints:
   - **Hosting & SPA routing:** Open `https://<PROJECT_ID>.web.app/`. On an empty database, `/` should show the spectator empty state (*No Cup Seasons Published Yet*) and `/live` should show the **Offline** state rather than a pulsing live indicator.
   - **Runtime Firebase discovery:** Request `https://<PROJECT_ID>.web.app/__/firebase/init.json` and confirm it returns JSON containing the expected `databaseURL`.
   - **Security rules:**
     - `GET https://<RTDB_URL>/live/meta.json` returns `200 OK` with `null` (until first event stream) or a `LiveEventMeta` object.
     - `GET https://<RTDB_URL>/cups.json` returns `200 OK` with `null` or published cups.
     - `GET https://<RTDB_URL>/.json` (root read) returns `401 Unauthorized` / `Permission denied`.
     - Unauthenticated `PUT` to `/live/meta.json` or `/cups/test/config.json` returns `401 Unauthorized` / `Permission denied`.
   - **Security & cache headers:** Confirm HTML responses send `Cache-Control: no-cache, no-store, must-revalidate`, `/assets/**` sends `Cache-Control: public, max-age=31536000, immutable`, and responses include `X-Content-Type-Options: nosniff` and `Referrer-Policy: strict-origin-when-cross-origin`.

---

## Step 5: Connect a Custom Subdomain

Once Hosting has been initialized (either via the first deployment in Step 4 or by clicking through **Get started**), the Hosting dashboard displays the **Add custom domain** button.

1. In the Firebase Console, go to **Build → Hosting → Add custom domain**.
2. Enter your subdomain (for example, `simcup.example.org`).
3. Create the **TXT** verification record shown by Firebase in your DNS provider and wait for verification.
4. Create the **A** record(s) (or remove conflicting A/AAAA/CNAME records) as instructed by Firebase.
5. Wait for Firebase Hosting to finish **automatic managed SSL certificate provisioning** (typically 15–60 minutes after DNS propagates).
6. Verify `https://simcup.example.org` and `https://simcup.example.org/__/firebase/init.json` load over HTTPS with a valid certificate.

---

## Step 6: Install `vd-cli` & Set Up Race Director Authentication

### Installing `vd-cli` (Prebuilt Binaries)

Download the prebuilt archive matching your Race Director machine from **GitHub Releases** (`https://github.com/<OWNER>/<REPO>/releases`):

- **`vd-cli-latest`** — rolling prerelease updated from `main` for the latest build.
- **`v*` tags** — immutable versioned releases for pinned event setups.
  - **Release verification checklist:** Cut an immutable `v0.1.0` tag (`git tag v0.1.0 && git push origin v0.1.0`) to verify the non-prerelease GitHub Release workflow path builds and publishes all platform archives and `SHA256SUMS.txt`.

| Platform | Archive |
| :--- | :--- |
| Windows (x86_64) | `vd-cli-windows-x86_64.zip` |
| Linux (x86_64) | `vd-cli-linux-x86_64.tar.gz` |
| macOS (Apple Silicon) | `vd-cli-macos-arm64.tar.gz` |
| macOS (Intel) | `vd-cli-macos-x86_64.tar.gz` |

Also download `SHA256SUMS.txt` from the same release to verify archive integrity before extracting.

#### Verify Checksums

- **Windows (PowerShell):**

  ```powershell
  Get-FileHash -Algorithm SHA256 .\vd-cli-windows-x86_64.zip
  Get-Content .\SHA256SUMS.txt
  ```

- **Linux:**

  ```bash
  sha256sum -c SHA256SUMS.txt --ignore-missing
  ```

- **macOS:**

  ```bash
  shasum -a 256 -c SHA256SUMS.txt --ignore-missing
  ```

#### Extract & Handle Unsigned Binary Warnings

Release binaries are currently unsigned, so your OS may display a warning on first launch:

- **Windows:** Extract `vd-cli-windows-x86_64.zip` (for example with `Expand-Archive`). If Windows SmartScreen blocks execution, run `Unblock-File .\vd-cli.exe` in PowerShell (or click **More info → Run anyway** in the prompt).
- **Linux:** Extract `tar -xzf vd-cli-linux-x86_64.tar.gz`, mark the binary executable with `chmod +x vd-cli`, and move it onto your `PATH` (for example `/usr/local/bin/vd-cli`).
- **macOS:** Extract `tar -xzf vd-cli-macos-arm64.tar.gz` (or `vd-cli-macos-x86_64.tar.gz`). If Gatekeeper blocks the binary, clear the quarantine attribute with `xattr -d com.apple.quarantine ./vd-cli` and ensure it is executable (`chmod +x ./vd-cli`).

#### Verify Installation

Confirm the CLI executes and prints its version:

```bash
vd-cli --version
```

When running a live session or local replay, open `http://127.0.0.1:<PORT>/overlay` (using the local overlay port printed by `vd-cli`, or the default port) in a browser or OBS Browser Source to confirm the embedded overlay responds.

### Configuring Race Director Authentication

`vd-cli` authenticates Realtime Database writes with **Firebase Authentication (Email/Password + Refresh Token)** and automatically refreshes the 1-hour ID token during multi-hour events—proactively **5 minutes before expiry** via the injected clock, plus a single forced-refresh retry if RTDB returns HTTP `401 Unauthorized`.

1. In the Firebase Console, open **Build → Authentication → Sign-in method** and enable **Email/Password**.
2. Open **Authentication → Users** and manually create one account per Race Director. Leave public self-signup disabled (or optionally tighten `database.rules.json` to an explicit UID allowlist).
3. On the Race Director machine, sign in once to store a refresh token:

   ```bash
   vd-cli auth login --hosting-url https://simcup.example.org
   ```

   - `--hosting-url` automatically discovers and saves both the Firebase Web API key and `databaseUrl` from `/__/firebase/init.json` (older auth files containing `hostingUrl` without `databaseUrl` lazily fetch and cache `databaseUrl` on first use).
   - Use `--api-key <WEB_API_KEY>` instead of `--hosting-url` when you do not want to auto-discover from `/__/firebase/init.json` (in that case, pass `--firebase-url` on commands).
   - Pass `--password-env <ENV>` for non-interactive setups (otherwise `vd-cli` reads the password with masked terminal input).
   - Credentials are saved atomically in the OS user config directory: `%APPDATA%\vd-cli\firebase-auth.json` on Windows, or `$XDG_CONFIG_HOME/vd-cli/firebase-auth.json` (falling back to `$HOME/.config/vd-cli/firebase-auth.json`) on Unix with `0o600` permissions.

4. Check or clear the stored session at any time:

   ```bash
   vd-cli auth status
   vd-cli auth logout
   ```

5. Run live events and cup commands with zero Firebase URL flags—no manual token pasting or mid-event renewal is required:

   ```bash
   vd-cli run --event-id 01-opener --cup-id 2026-cup
   vd-cli cup list
   ```

   - Pass `--firebase-url "<rtdb-url>"` as an explicit override (for example, to target the local emulator or a secondary database).
   - Pass `--no-firebase` on `run` or `resume` to opt out of Firebase and run local-only tests while logged in.
   - `replay` stays local-only by default; pass `--firebase` to opt into streaming to Firebase.
   - Auth resolution precedence is `VD_FIREBASE_AUTH` → `VD_FIREBASE_REFRESH_TOKEN` + `VD_FIREBASE_API_KEY` → stored credentials file. A loopback safety guard skips auto-loading the default production credentials file when targeting `127.0.0.1`, `localhost`, or `[::1]` (unless `--auth-file` is passed explicitly).

6. Scaffold starter configuration files on a new Race Director machine with `vd-cli init`:

   ```bash
   vd-cli init --dir ./event-config --cup-id 2026-cup --cup-title "2026 Sim Cup"
   ```

   - Writes starter `vd-cli.toml` and `cup-config.json` files inside the target directory (`--dir` defaults to the current directory).
   - Customize defaults with `--cup-id` and `--cup-title`; pass `--force` to overwrite existing files.
   - **Optional `pilotAliases` in `cup-config.json`:** Add a `"pilotAliases"` map (for example, `{"oldname": "NewName", "uid:42": "CanonicalName"}`) to merge renamed pilots or updated simulator user IDs across Cup rounds under one canonical display name. `"uid:<id>"` entries take precedence over case-insensitive trimmed name keys.

7. Race-day TUI overrides and recovery controls:

   - **Heat Editor (`[E]`):** During Finals, open the Heat Editor to manually adjust a pilot's heat outcome (position, points, `DNS`, or `DQ` with `0` points) and attach an optional Race Director note explaining the override.
   - **Pilot Merge in Time Trials (`[R]` → `[M]`):** From the Time Trials view, press `[R]` to open the roster/review list and `[M]` to merge duplicate entries for a pilot who reconnected under a different display name or UID.

8. Race-night heartbeat and client staleness behavior:

   - While broadcasting to Firebase, `vd-cli` refreshes `/live/meta` with a heartbeat every **60 seconds** (`updatedAt` updated even during quiet periods between heats).
   - Web clients (`/live` and live `/overlay`) enforce a **3-minute (`180_000 ms`)** staleness timeout: if `meta.active` remains `true` without a fresh `updatedAt` for more than `180_000 ms`, the client automatically transitions to **Offline** and displays a heartbeat timeout notice until a fresh heartbeat arrives.

9. After rehearsals or cancelled events, clear `/live` or remove test records from RTDB:

   ```bash
   vd-cli live clear
   vd-cli cup delete-race <race-slug> --cup-id <cup-id>
   vd-cli cup delete-cup <cup-id>
   ```

   - Both `delete-race` and `delete-cup` prompt for interactive confirmation before deleting data from Firebase RTDB; pass `--yes` to confirm non-interactively.

10. Local Firebase RTDB Emulator runs continue to use `VD_FIREBASE_AUTH=owner`.
