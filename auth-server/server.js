const express = require('express');
const crypto = require('crypto');

const app = express();
app.disable('x-powered-by');
app.set('trust proxy', 1);
app.use(express.json({ limit: '16kb' }));
app.use(express.urlencoded({ extended: false, limit: '16kb' }));

if (process.env.NODE_ENV === 'production' && !process.env.OAUTH_REDIRECT_URL) {
  throw new Error('OAUTH_REDIRECT_URL must be set in production');
}

const PORT = process.env.PORT || 3001;
const GOOGLE_CLIENT_ID = process.env.GOOGLE_CLIENT_ID;
const GOOGLE_CLIENT_SECRET = process.env.GOOGLE_CLIENT_SECRET;
const TTL = 300000; // 5 minutes

const DRIVE_SCOPES = [
  'https://www.googleapis.com/auth/drive',
  'https://www.googleapis.com/auth/userinfo.email',
].join(' ');

// No Origin is allowed: the desktop client sends none, and no CORS is granted.
// The one browser exception is the sign-in interstitial's own form POST to
// /auth/google/start: browsers always send Origin on a form POST, and it is
// same-origin by construction (the form is served by this server).
function sameOriginPost(req) {
  if (req.method !== 'POST' || req.path !== '/auth/google/start') return false;
  try {
    const originHost = new URL(req.headers.origin).host;
    const reqHost = String(req.headers['x-forwarded-host'] || req.headers.host || '')
      .split(',')[0]
      .trim();
    return !!reqHost && originHost === reqHost;
  } catch {
    return false;
  }
}

app.use((req, res, next) => {
  if (req.headers.origin && !sameOriginPost(req)) {
    return res.status(403).json({ error: 'forbidden_origin' });
  }
  next();
});

// 60 requests per minute per IP on /auth/*.
const rateStore = new Map();
app.use('/auth', (req, res, next) => {
  // req.ip (via trust proxy) is the rendered client; the first
  // X-Forwarded-For entry is client-supplied and would defeat the limit.
  const ip = req.ip || 'unknown';
  const now = Date.now();
  let entry = rateStore.get(ip);
  if (!entry || now - entry.windowStart >= 60000) {
    entry = { count: 0, windowStart: now };
    rateStore.set(ip, entry);
  }
  entry.count += 1;
  if (entry.count > 60) return res.status(429).json({ error: 'rate_limited' });
  next();
});

function getRedirectUri(req) {
  if (process.env.OAUTH_REDIRECT_URL) return process.env.OAUTH_REDIRECT_URL;
  const proto = String(req.headers['x-forwarded-proto'] || req.protocol || 'https').split(',')[0].trim();
  const host = String(req.headers['x-forwarded-host'] || req.headers.host || '').split(',')[0].trim();
  return `${proto}://${host}/auth/callback`;
}

// In-memory stores, all with a 5-minute TTL. Sessions are keyed by the desktop's nonce.
const pendingStore = new Map(); // nonce -> { nonce, createdAt }
const stateStore = new Map(); // state -> { nonce, createdAt }
const sessionStore = new Map(); // nonce -> tokens | { error, error_description }, createdAt

setInterval(() => {
  const now = Date.now();
  for (const [key, entry] of pendingStore) if (now - entry.createdAt > TTL) pendingStore.delete(key);
  for (const [key, entry] of stateStore) if (now - entry.createdAt > TTL) stateStore.delete(key);
  for (const [key, entry] of sessionStore) if (now - entry.createdAt > TTL) sessionStore.delete(key);
  for (const [key, entry] of rateStore) if (now - entry.windowStart >= 60000) rateStore.delete(key);
}, 30000);

function escapeHtml(value) {
  return String(value ?? '')
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;')
    .replaceAll("'", '&#39;');
}

function renderPage(res, title, message) {
  return res.status(200).type('html').send(
    `<!doctype html><html lang="en"><head><meta charset="utf-8">` +
    `<meta name="viewport" content="width=device-width, initial-scale=1">` +
    `<title>${escapeHtml(title)}</title>` +
    `<style>body{font-family:system-ui,sans-serif;margin:0;min-height:100vh;display:grid;place-items:center;background:#101210;color:#eceee9}` +
    `main{max-width:32rem;padding:2rem;text-align:center}p{line-height:1.5;color:#c6cbc3}</style></head>` +
    `<body><main><h1>${escapeHtml(title)}</h1><p>${escapeHtml(message)}</p></main></body></html>`
  );
}

app.get('/', (req, res) => {
  res.json({ service: 'Duvy Auth', version: '1.0.0' });
});

app.get('/health', (req, res) => {
  res.json({ status: 'ok', configured: !!(GOOGLE_CLIENT_ID && GOOGLE_CLIENT_SECRET) });
});

function validNonce(nonce) {
  return typeof nonce === 'string' && nonce.length >= 16 && nonce.length <= 128;
}

// A bare GET link must never silently complete sign-in: anyone can mail a
// victim a link with their own nonce. The interstitial makes the human press
// Continue, and from there a random flow cookie binds this browser to the
// pending nonce, so the callback only honors a flow this browser started.
app.get('/auth/google', (req, res) => {
  const nonce = req.query.nonce;
  if (!validNonce(nonce)) {
    return res.status(400).json({ error: 'A valid nonce parameter is required (16-128 chars)' });
  }
  const page =
    '<!doctype html><html lang="en"><head><meta charset="utf-8">' +
    '<meta name="viewport" content="width=device-width, initial-scale=1">' +
    '<title>Continue to Google sign-in</title>' +
    '<style>body{font-family:system-ui,sans-serif;margin:0;min-height:100vh;display:grid;place-items:center;background:#101210;color:#eceee9}' +
    'main{max-width:32rem;padding:2rem;text-align:center}p{line-height:1.5;color:#c6cbc3}' +
    'button{font:inherit;padding:.6rem 1.2rem;border:0;border-radius:.5rem;background:#eceee9;color:#101210;cursor:pointer}</style></head>' +
    '<body><main><h1>Connect Google Drive to Duvy</h1>' +
    '<p>Only continue if you just started sign-in from the Duvy app. You will be asked to grant ' +
    'Google Drive access to the Duvy sign-in server.</p>' +
    '<form method="post" action="/auth/google/start">' +
    '<input type="hidden" name="nonce" value="' + escapeHtml(nonce) + '">' +
    '<button type="submit">Continue to Google</button></form></main></body></html>';
  return res.status(200).type('html').send(page);
});

app.post('/auth/google/start', (req, res) => {
  const nonce = req.body ? req.body.nonce : undefined;
  if (!validNonce(nonce)) {
    return res.status(400).json({ error: 'A valid nonce parameter is required (16-128 chars)' });
  }
  if (!GOOGLE_CLIENT_ID) {
    return res.status(500).json({ error: 'GOOGLE_CLIENT_ID not configured' });
  }

  const flowId = crypto.randomUUID();
  pendingStore.set(nonce, { nonce, flowId, createdAt: Date.now() });
  const state = crypto.randomUUID();
  stateStore.set(state, { nonce, createdAt: Date.now() });
  res.cookie('duvy_flow', flowId, {
    httpOnly: true,
    sameSite: 'lax',
    path: '/auth',
    maxAge: TTL,
    secure: req.secure || process.env.NODE_ENV === 'production',
  });

  const authUrl = new URL('https://accounts.google.com/o/oauth2/v2/auth');
  authUrl.searchParams.set('client_id', GOOGLE_CLIENT_ID);
  authUrl.searchParams.set('redirect_uri', getRedirectUri(req));
  authUrl.searchParams.set('response_type', 'code');
  authUrl.searchParams.set('scope', DRIVE_SCOPES);
  authUrl.searchParams.set('access_type', 'offline');
  authUrl.searchParams.set('prompt', 'consent');
  authUrl.searchParams.set('state', state);
  return res.redirect(authUrl.toString());
});

app.get('/auth/callback', async (req, res) => {
  const { code, error, error_description: errorDescription, state } = req.query;

  // Expiry is enforced on read, not only by the sweeper.
  const fresh = (entry) => (entry && Date.now() - entry.createdAt <= TTL ? entry : undefined);

  let nonce = null;
  if (state && typeof state === 'string') {
    const stateData = fresh(stateStore.get(state));
    if (stateData) nonce = stateData.nonce;
  }
  const consumeState = () => {
    if (state && typeof state === 'string') stateStore.delete(state);
  };

  const fail = (errCode, errDescription) => {
    if (nonce) {
      sessionStore.set(nonce, {
        error: String(errCode),
        error_description: errDescription ? String(errDescription) : undefined,
        createdAt: Date.now(),
      });
      pendingStore.delete(nonce);
    }
    return renderPage(res, 'Sign-in did not complete', `${errCode}${errDescription ? `: ${errDescription}` : ''}. You can close this tab and return to Duvy.`);
  };

  if (error) {
    consumeState();
    return fail(error, errorDescription);
  }
  if (!state) return renderPage(res, 'Sign-in did not complete', 'invalid_state. You can close this tab and return to Duvy.');
  if (!nonce) return renderPage(res, 'Sign-in did not complete', 'invalid_state. You can close this tab and return to Duvy.');
  // The browser that started the flow carries its cookie; anything else is
  // not the sign-in the viewer chose.
  const flowCookie = String(req.headers.cookie || '')
    .split(';')
    .map((part) => part.trim())
    .find((part) => part.startsWith('duvy_flow='))
    ?.slice('duvy_flow='.length);
  const pending = fresh(pendingStore.get(nonce));
  if (!pending || !flowCookie || pending.flowId !== flowCookie) {
    // Not the browser that started this flow: leave the state and the
    // pending flow intact so the real sign-in can still complete. A leaked
    // state value alone must not be able to kill it.
    return renderPage(res, 'Sign-in did not complete', 'invalid_flow. You can close this tab and return to Duvy.');
  }
  consumeState();
  if (!code) return fail('no_code', undefined);

  try {
    const tokenResponse = await fetch('https://oauth2.googleapis.com/token', {
      method: 'POST',
      signal: AbortSignal.timeout(10000),
      headers: { 'Content-Type': 'application/x-www-form-urlencoded' },
      body: new URLSearchParams({
        client_id: GOOGLE_CLIENT_ID,
        client_secret: GOOGLE_CLIENT_SECRET,
        code: String(code),
        grant_type: 'authorization_code',
        redirect_uri: getRedirectUri(req),
      }),
    });
    const tokens = await tokenResponse.json().catch(() => ({}));

    if (!tokenResponse.ok || tokens.error) {
      console.error(`[auth] token exchange failed: ${tokens.error || tokenResponse.status}`);
      return fail(tokens.error || 'token_exchange_failed', tokens.error_description);
    }

    let email = null;
    try {
      const userResponse = await fetch('https://www.googleapis.com/oauth2/v3/userinfo', {
        headers: { Authorization: `Bearer ${tokens.access_token}` },
        signal: AbortSignal.timeout(10000),
      });
      if (userResponse.ok) {
        const user = await userResponse.json().catch(() => ({}));
        email = user.email || null;
      }
    } catch {
      email = null;
    }

    sessionStore.set(nonce, {
      access_token: tokens.access_token,
      refresh_token: tokens.refresh_token,
      expires_in: tokens.expires_in,
      token_type: tokens.token_type,
      email,
      createdAt: Date.now(),
    });
    pendingStore.delete(nonce);
    return renderPage(res, 'Duvy', 'You can close this tab and return to Duvy.');
  } catch {
    console.error('[auth] token exchange network failure');
    return fail('token_exchange_failed', undefined);
  }
});

app.get('/auth/session/:nonce', (req, res) => {
  const { nonce } = req.params;
  const entry = sessionStore.get(nonce);
  if (!entry || Date.now() - entry.createdAt > TTL) {
    if (entry) sessionStore.delete(nonce);
    return res.status(404).json({ error: 'pending' });
  }
  sessionStore.delete(nonce);

  if (entry.error) {
    return res.status(400).json({ error: entry.error, error_description: entry.error_description });
  }
  return res.json({
    access_token: entry.access_token,
    refresh_token: entry.refresh_token,
    expires_in: entry.expires_in,
    token_type: entry.token_type,
    email: entry.email,
  });
});

app.post('/auth/refresh', async (req, res) => {
  const refresh_token = req.body ? req.body.refresh_token : undefined;
  if (!refresh_token || typeof refresh_token !== 'string') {
    return res.status(400).json({ error: 'refresh_token required' });
  }

  try {
    const tokenResponse = await fetch('https://oauth2.googleapis.com/token', {
      method: 'POST',
      signal: AbortSignal.timeout(10000),
      headers: { 'Content-Type': 'application/x-www-form-urlencoded' },
      body: new URLSearchParams({
        client_id: GOOGLE_CLIENT_ID,
        client_secret: GOOGLE_CLIENT_SECRET,
        refresh_token,
        grant_type: 'refresh_token',
      }),
    });
    const tokens = await tokenResponse.json().catch(() => ({}));
    if (!tokenResponse.ok || tokens.error) {
      return res.status(400).json({ error: tokens.error || 'refresh_failed' });
    }
    const body = {
      access_token: tokens.access_token,
      expires_in: tokens.expires_in,
      token_type: tokens.token_type,
    };
    if (tokens.refresh_token) body.refresh_token = tokens.refresh_token;
    return res.json(body);
  } catch {
    console.error('[auth] refresh network failure');
    return res.status(500).json({ error: 'refresh_failed' });
  }
});

app.use((req, res) => {
  res.status(404).json({ error: 'not_found' });
});

// Malformed JSON bodies get JSON, not Express's default HTML error.
app.use((err, req, res, next) => {
  if (res.headersSent) return next(err);
  const status = err && err.type === 'entity.too.large' ? 413 : 400;
  return res.status(status).json({ error: status === 413 ? 'payload_too_large' : 'invalid_json' });
});

app.listen(PORT, () => {
  console.log(`[auth] Duvy Auth listening on port ${PORT} (configured: ${!!(GOOGLE_CLIENT_ID && GOOGLE_CLIENT_SECRET)})`);
});
