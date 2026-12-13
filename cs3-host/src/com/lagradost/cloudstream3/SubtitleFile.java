package com.lagradost.cloudstream3;

public class SubtitleFile {
    private String url;
    private String lang;

    public SubtitleFile(String url, String lang) {
        this.url = url;
        this.lang = lang;
    }

    public String getUrl() { return url; }
    public void setUrl(String url) { this.url = url; }
    public String getLang() { return lang; }
    public void setLang(String lang) { this.lang = lang; }
}
