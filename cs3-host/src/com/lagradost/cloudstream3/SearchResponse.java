package com.lagradost.cloudstream3;

import java.util.List;

public abstract class SearchResponse {
    protected String name;
    protected String url;
    protected String apiName;
    protected TvType type;
    protected String posterUrl;
    protected Integer year;
    protected Score score;
    protected SearchQuality quality = SearchQuality.Hd;
    protected Float rating;
    protected List<String> tags;

    protected SearchResponse(String name, String url, String apiName, TvType type,
                             String posterUrl, Integer year, Score score,
                             SearchQuality quality, Float rating, List<String> tags) {
        this.name = name;
        this.url = url;
        this.apiName = apiName;
        this.type = type;
        this.posterUrl = posterUrl;
        this.year = year;
        this.score = score;
        if (quality != null) this.quality = quality;
        this.rating = rating;
        this.tags = tags;
    }

    public String getName() { return name; }
    public void setName(String name) { this.name = name; }
    public String getUrl() { return url; }
    public void setUrl(String url) { this.url = url; }
    public String getApiName() { return apiName; }
    public void setApiName(String apiName) { this.apiName = apiName; }
    public TvType getType() { return type; }
    public void setType(TvType type) { this.type = type; }
    public String getPosterUrl() { return posterUrl; }
    public void setPosterUrl(String posterUrl) { this.posterUrl = posterUrl; }
    public Integer getYear() { return year; }
    public void setYear(Integer year) { this.year = year; }
    public Score getScore() { return score; }
    public void setScore(Score score) { this.score = score; }
    public SearchQuality getQuality() { return quality; }
    public void setQuality(SearchQuality quality) { this.quality = quality; }
    public Float getRating() { return rating; }
    public void setRating(Float rating) { this.rating = rating; }
    public List<String> getTags() { return tags; }
    public void setTags(List<String> tags) { this.tags = tags; }
}
