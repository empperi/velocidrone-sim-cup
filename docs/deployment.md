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

## Step 6: Operational Note on `vd-cli` Live Publishing Auth

> **Important limitation:** `vd-cli` currently authenticates RTDB writes using a static token supplied via the `VD_FIREBASE_AUTH` environment variable.

- Short-lived Google **OAuth2 access tokens** and **Firebase ID tokens** expire after **1 hour**, so a static token pasted at the start of a multi-hour race will stop authenticating writes once it expires unless manually renewed.
- Legacy Firebase **Database Secrets** are deprecated by Google and should not be used for new production setups.
- Automatic credential refresh (for example, OAuth2 / Firebase Auth token refresh during live events and long-running `vd-cli` sessions) is out of scope for this deployment setup and is planned as a dedicated follow-up track.
