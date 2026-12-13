package com.lagradost.cloudstream3;

public class Episode {
    protected String data;
    protected String name;
    protected Integer season;
    protected Integer episode;
    protected String posterUrl;
    protected Integer rating;
    protected String description;
    protected String date;
    protected Score score;

    public Episode(String data) {
        this.data = data;
    }

    public Episode(String data, String name) {
        this.data = data;
        this.name = name;
    }

    public Episode(String data, String name, Integer season, Integer episode,
                   String posterUrl, Integer rating, String description, String date, Score score) {
        this.data = data;
        this.name = name;
        this.season = season;
        this.episode = episode;
        this.posterUrl = posterUrl;
        this.rating = rating;
        this.description = description;
        this.date = date;
        this.score = score;
    }

    public String getData() { return data; }
    public void setData(String data) { this.data = data; }
    public String getName() { return name; }
    public void setName(String name) { this.name = name; }
    public Integer getSeason() { return season; }
    public void setSeason(Integer season) { this.season = season; }
    public Integer getEpisode() { return episode; }
    public void setEpisode(Integer episode) { this.episode = episode; }
    public String getPosterUrl() { return posterUrl; }
    public void setPosterUrl(String posterUrl) { this.posterUrl = posterUrl; }
    public Integer getRating() { return rating; }
    public void setRating(Integer rating) { this.rating = rating; }
    public String getDescription() { return description; }
    public void setDescription(String description) { this.description = description; }
    public String getDate() { return date; }
    public void setDate(String date) { this.date = date; }
    public Score getScore() { return score; }
    public void setScore(Score score) { this.score = score; }
}
