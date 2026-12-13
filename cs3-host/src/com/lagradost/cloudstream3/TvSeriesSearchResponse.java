package com.lagradost.cloudstream3;

import java.util.List;

public class TvSeriesSearchResponse extends SearchResponse {
    private Integer episodes;

    public TvSeriesSearchResponse(String name, String url, String apiName, TvType type,
                                  String posterUrl, Integer year, Score score,
                                  SearchQuality quality, Float rating, List<String> tags) {
        super(name, url, apiName, type, posterUrl, year, score, quality, rating, tags);
    }

    public Integer getEpisodes() { return episodes; }
    public void setEpisodes(Integer episodes) { this.episodes = episodes; }
}
