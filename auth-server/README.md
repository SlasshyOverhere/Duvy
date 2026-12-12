# Duvy Auth Server

Small OAuth broker for Duvy desktop sign-in. It holds the Google client secret
server-side, so the secret never ships in the desktop app.

Flow: the desktop app opens `/auth/google?nonce=<random>` in the browser, which
serves a Continue interstitial; pressing Continue POSTs to `/auth/google/start`,
which sets a browser flow cookie and redirects to Google consent. Google redirects to
`/auth/callback` on this server, and the desktop app polls `/auth/session/:nonce`
for the tokens. There is no localhost callback on the desktop.

State is in memory only (5-minute TTL). Restarting the server drops any
in-flight sign-ins; the user simply signs in again.

## Local run

Requires Node >= 18. There is no dotenv: Render injects env vars in
production, and locally you set them in your shell.

```bash
cd auth-server
npm install
```

PowerShell:

```powershell
$env:PORT = "3001"
$env:GOOGLE_CLIENT_ID = "your-google-client-id"
$env:GOOGLE_CLIENT_SECRET = "your-google-client-secret"
# Optional: $env:OAUTH_REDIRECT_URL = "http://localhost:3001/auth/callback"
npm start
```

Bash:

```bash
export PORT=3001
export GOOGLE_CLIENT_ID="your-google-client-id"
export GOOGLE_CLIENT_SECRET="your-google-client-secret"
# Optional: export OAUTH_REDIRECT_URL="http://localhost:3001/auth/callback"
npm start
```

`.env.example` lists the variables as a reference; the server does not read a
`.env` file.

## Google Cloud setup

1. In Google Cloud Console, create (or reuse) a project with the **Google
   Drive API** enabled (APIs & Services > Library).
2. Create an OAuth client of type **Web application**
   (APIs & Services > Credentials > Create Credentials > OAuth client ID).
3. Under **Authorized redirect URIs**, add exactly:
   `https://<your-render-service>.onrender.com/auth/callback`
   (use your real Render service URL; for purely local testing use
   `http://localhost:3001/auth/callback` instead and set
   `OAUTH_REDIRECT_URL` to the same value).
4. Configure the **OAuth consent screen**: External, add the Drive and
   `userinfo.email` scopes, and add your Google account as a **test user**
   while the app is unpublished. Unverified External apps can only sign in
   listed test users.
5. Copy the client ID and client secret into the server's env vars (below).

## Render deploy

Option A, manual web service:

1. New Web Service from this repo, with **root directory** `auth-server`
   (the repo root contains the Tauri app, so the root directory matters).
2. Build command: `npm ci`. Start command: `npm start`.
3. Set env vars: `GOOGLE_CLIENT_ID`, `GOOGLE_CLIENT_SECRET`, `OAUTH_REDIRECT_URL`
   (set it to `https://<your-render-service>.onrender.com/auth/callback`) and
   `NODE_ENV=production`. `OAUTH_REDIRECT_URL` is optional only outside production;
   the server refuses to start in production without it.
4. `PORT` is provided by Render automatically.

Option B, Blueprint: point Render at `auth-server/render.yaml` in this repo.
It defines the `duvy-auth` web service with the same build/start commands and
`sync: false` env vars, which you fill in during setup.

Note: the Render free tier sleeps after inactivity, and the first sign-in
after a sleep cold-starts in roughly 50 seconds. The first browser open may
be slow; retries work because the flow is stateless until consent.

## Environment variables

| Variable | Required | Description |
|---|---|---|
| `PORT` | Render provides | Listen port (default `3001` locally) |
| `GOOGLE_CLIENT_ID` | Yes | Google OAuth Web client ID |
| `GOOGLE_CLIENT_SECRET` | Yes | Google OAuth Web client secret |
| `OAUTH_REDIRECT_URL` | Yes in production | Exact redirect URI; required when `NODE_ENV=production` (the blueprint sets it), otherwise defaults to derived `https://<host>/auth/callback` |

## Endpoints

| Route | What |
|---|---|
| `GET /` | `{ service: "Duvy Auth", version: "1.0.0" }` |
| `GET /health` | `{ status: "ok", configured: boolean }` |
| `GET /auth/google?nonce=<16-128 chars>` | Validates nonce, serves the Continue interstitial |
| `POST /auth/google/start` | Sets the flow cookie, redirects to Google consent |
| `GET /auth/callback` | Google redirects here; exchanges the code, stores tokens by nonce |
| `GET /auth/session/:nonce` | `404 pending` while waiting, `200` tokens once ready (consumed), `400` on flow failure |
| `POST /auth/refresh` | `{ refresh_token }` in; fresh access token out |

## Desktop app wiring

The desktop app only needs the service URL, for example
`https://duvy-auth.onrender.com`. It opens
`<url>/auth/google?nonce=<random 16-128 chars>`, then polls
`<url>/auth/session/<nonce>`, and calls `<url>/auth/refresh` when the access
token expires. No client secret is needed on the desktop.

## Security notes

- `GOOGLE_CLIENT_SECRET` exists only in this server's env, never in the app.
- No CORS headers are sent, and requests carrying an `Origin` header are
  rejected; the desktop client sends none.
- Tokens are held in memory for at most 5 minutes and deleted once the
  desktop app collects them. Auth codes, tokens, and nonces are never logged.
- `/auth/*` is rate limited per IP (60 requests/minute).
