// Example local scraper, in the exact shape Nuvio and Duvy both run.
//
// Point BASE_URL at a site whose watch pages link straight to media files,
// keep the path shape below (or adapt it), and serve this folder anywhere:
//   bunx serve examples/local-scraper        (or any static file server)
// then add http://<your-lan-ip>:3000/manifest.json in
// Duvy Settings -> Addons -> Local scrapers, or the same URL in Nuvio under
// Settings -> Plugins. See docs/SCRAPERS.md for the full contract.

var BASE_URL = "https://example.com";

var WORKING_HEADERS = {
  "User-Agent":
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
  "Referer": BASE_URL + "/",
};

function qualityFromText(text) {
  var match = String(text || "").match(/(2160p|1080p|720p|480p|4K)/i);
  if (!match) return "Unknown";
  return match[1].toLowerCase() === "4k" ? "4K" : match[1].toLowerCase();
}

// Media links out of a watch page, through cheerio when the runtime offers
// it and a plain regex when it does not.
function extractLinks(html) {
  var found = [];
  try {
    var cheerio = require("cheerio-without-node-native");
    var load =
      (cheerio && cheerio.load) ||
      (cheerio && cheerio.default && cheerio.default.load);
    if (load) {
      var $ = load(html);
      $("a").each(function (_index, el) {
        var href = $(el).attr("href");
        if (href && /\.(m3u8|mp4|mkv)(\?|$)/i.test(href)) {
          found.push({ url: href, label: $(el).text() });
        }
      });
      return found;
    }
  } catch (e) {
    // No cheerio in this runtime: fall through to the regex scan.
  }
  var pattern = /href=["']([^"']+\.(?:m3u8|mp4|mkv)(?:\?[^"']*)?)["']/gi;
  var match;
  while ((match = pattern.exec(html)) !== null) {
    found.push({ url: match[1], label: "" });
  }
  return found;
}

function getStreams(tmdbId, mediaType, seasonNum, episodeNum) {
  var path =
    mediaType === "tv"
      ? "/watch/tv/" + tmdbId + "/" + (seasonNum || 1) + "/" + (episodeNum || 1)
      : "/watch/movie/" + tmdbId;

  return fetch(BASE_URL + path, { headers: WORKING_HEADERS })
    .then(function (response) {
      if (!response.ok) throw new Error("HTTP " + response.status);
      return response.text();
    })
    .then(function (html) {
      var seen = {};
      var streams = [];
      extractLinks(html).forEach(function (link) {
        var url = link.url;
        if (url.indexOf("http") !== 0) {
          url = BASE_URL + (url.charAt(0) === "/" ? "" : "/") + url;
        }
        if (seen[url]) return;
        seen[url] = true;
        streams.push({
          name: "Example Server",
          title: "Example stream",
          url: url,
          quality: qualityFromText(link.label + " " + url),
          size: "Unknown",
          headers: WORKING_HEADERS,
          provider: "example",
        });
      });
      return streams;
    })
    .catch(function () {
      return [];
    });
}

// Nuvio's Hermes sandbox and Duvy's worker both hand the script a
// CommonJS-style module; older single-file scrapers set a global instead.
if (typeof module !== "undefined" && module.exports) {
  module.exports = { getStreams: getStreams };
} else {
  global.getStreams = getStreams;
}
