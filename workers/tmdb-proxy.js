// TMDB proxy: keeps the read token server-side and caches every response.
// Deploy: paste this into a Cloudflare Worker, set TMDB_TOKEN as a secret,
// then copy the worker URL into PROXY in src-tauri/src/tmdb.rs.
// Abuse note: any desktop app proxy is callable by anyone who finds the URL.
// Rate-limit the worker route in the Cloudflare dashboard (WAF rate
// limiting rule); the query allowlist below keeps cache keys canonical.

// Person and collection pages are part of the details experience, so their
// paths are allowed too.
const ALLOWED = /^\/(movie|tv|search|find|trending|person|collection)\//;
const MAX_AGE = 21600;
const ALLOWED_PARAMS = new Set([
  "query", "page", "language", "include_adult", "include_image_language",
  "append_to_response", "sort_by", "with_genres", "without_genres", "with_people",
  "primary_release_year", "year", "region", "certification", "certification_country",
  "vote_average.gte", "vote_average.lte", "vote_count.gte", "search_type",
  "include_null_first_air_dates", "first_air_date_year", "air_date.gte", "air_date.lte",
  "primary_release_date.gte", "primary_release_date.lte", "external_source",
]);

export default {
  async fetch(request, env, ctx) {
    const url = new URL(request.url);
    if (request.method !== "GET" || url.pathname.includes("%") || !ALLOWED.test(url.pathname)) {
      return new Response("not found", { status: 404 });
    }
    if (!env.TMDB_TOKEN) {
      return new Response("not configured", { status: 503 });
    }
    url.searchParams.delete("api_key");
    for (const key of [...url.searchParams.keys()]) {
      if (!ALLOWED_PARAMS.has(key)) url.searchParams.delete(key);
    }

    const target = `https://api.themoviedb.org/3${url.pathname}${url.search}`;
    const cacheKey = new Request(target);
    const hit = await caches.default.match(cacheKey);
    if (hit) return hit;

    const upstream = await fetch(target, {
      signal: AbortSignal.timeout(10000),
      headers: {
        Authorization: `Bearer ${env.TMDB_TOKEN}`,
        Accept: "application/json",
      },
    });
    const response = new Response(await upstream.text(), {
      status: upstream.status,
      headers: {
        "content-type": "application/json",
        "cache-control": upstream.ok ? `public, max-age=${MAX_AGE}` : "no-store",
      },
    });
    if (upstream.ok) ctx.waitUntil(caches.default.put(cacheKey, response.clone()));
    return response;
  },
};
