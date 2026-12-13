package com.lagradost.cloudstream3;

import java.util.List;

public abstract class LoadResponse {
    public static final Companion Companion = new Companion();

    protected String name;
    protected String url;
    protected String apiName;
    protected TvType type;
    protected String data;
    protected String posterUrl;
    protected String backgroundPosterUrl;
    protected String logoUrl;
    protected Integer year;
    protected String plot;
    protected Double rating;
    protected List<String> tags;
    protected Integer duration;
    protected String trailer;
    protected Score score;
    protected List<ActorData> actors;
    protected List<LoadResponse> recommendations;
    protected String tmdbId;

    protected LoadResponse(String name, String url, String apiName, TvType type, String data) {
        this.name = name;
        this.url = url;
        this.apiName = apiName;
        this.type = type;
        this.data = data;
    }

    public String getName() { return name; }
    public void setName(String name) { this.name = name; }
    public String getUrl() { return url; }
    public void setUrl(String url) { this.url = url; }
    public String getApiName() { return apiName; }
    public void setApiName(String apiName) { this.apiName = apiName; }
    public TvType getType() { return type; }
    public void setType(TvType type) { this.type = type; }
    public String getData() { return data; }
    public void setData(String data) { this.data = data; }
    public String getPosterUrl() { return posterUrl; }
    public void setPosterUrl(String posterUrl) { this.posterUrl = posterUrl; }
    public String getBackgroundPosterUrl() { return backgroundPosterUrl; }
    public void setBackgroundPosterUrl(String v) { this.backgroundPosterUrl = v; }
    public String getLogoUrl() { return logoUrl; }
    public void setLogoUrl(String logoUrl) { this.logoUrl = logoUrl; }
    public Integer getYear() { return year; }
    public void setYear(Integer year) { this.year = year; }
    public String getPlot() { return plot; }
    public void setPlot(String plot) { this.plot = plot; }
    public Double getRating() { return rating; }
    public void setRating(Double rating) { this.rating = rating; }
    public List<String> getTags() { return tags; }
    public void setTags(List<String> tags) { this.tags = tags; }
    public Integer getDuration() { return duration; }
    public void setDuration(Integer duration) { this.duration = duration; }
    public String getTrailer() { return trailer; }
    public void setTrailer(String trailer) { this.trailer = trailer; }
    public Score getScore() { return score; }
    public void setScore(Score score) { this.score = score; }
    public List<ActorData> getActors() { return actors; }
    public void setActors(List<ActorData> actors) { this.actors = actors; }
    public List<LoadResponse> getRecommendations() { return recommendations; }
    public void setRecommendations(List<LoadResponse> recommendations) { this.recommendations = recommendations; }
    public String getTmdbId() { return tmdbId; }
    public void setTmdbId(String tmdbId) { this.tmdbId = tmdbId; }

    public static final class Companion {
        public void addTMDbId(LoadResponse response, String tmdbId) {
            if (response != null) response.tmdbId = tmdbId;
        }

        /** addTrailer is a suspend helper upstream; storing the URL is enough here. */
        public Object addTrailer(LoadResponse response, String trailerUrl, String trailerName,
                                   boolean autoStart, kotlin.coroutines.Continuation<? super kotlin.Unit> cont) {
            if (response != null) response.trailer = trailerUrl;
            return kotlin.Unit.INSTANCE;
        }

        public static Object addTrailer$default(Companion self, LoadResponse response, String trailerUrl,
                                                  String trailerName, boolean autoStart,
                                                  kotlin.coroutines.Continuation<? super kotlin.Unit> cont,
                                                  int mask, Object marker) {
            return self.addTrailer(response, trailerUrl, trailerName, autoStart, cont);
        }
    }
}
