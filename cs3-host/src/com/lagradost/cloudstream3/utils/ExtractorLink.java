package com.lagradost.cloudstream3.utils;

import java.util.HashMap;
import java.util.Map;

public class ExtractorLink {
    protected String source;
    protected String name;
    protected String url;
    protected String referer;
    protected int quality = Qualities.Unknown.getValue();
    protected ExtractorLinkType type = ExtractorLinkType.INFER_TYPE;
    protected Map<String, String> headers = new HashMap<>();

    public ExtractorLink(String source, String name, String url, ExtractorLinkType type) {
        this.source = source;
        this.name = name;
        this.url = url;
        if (type != null) this.type = type;
    }

    public String getSource() { return source; }
    public void setSource(String source) { this.source = source; }
    public String getName() { return name; }
    public void setName(String name) { this.name = name; }
    public String getUrl() { return url; }
    public void setUrl(String url) { this.url = url; }
    public String getReferer() { return referer; }
    public void setReferer(String referer) { this.referer = referer; }
    public int getQuality() { return quality; }
    public void setQuality(int quality) { this.quality = quality; }
    public ExtractorLinkType getType() { return type; }
    public void setType(ExtractorLinkType type) { this.type = type; }
    public Map<String, String> getHeaders() { return headers; }
    public void setHeaders(Map<String, String> headers) { this.headers = headers; }
}
