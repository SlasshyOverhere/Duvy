package com.lagradost.cloudstream3;

public class MainPageRequest {
    private String name;
    private String data;

    public MainPageRequest(String name, String data) {
        this.name = name;
        this.data = data;
    }

    public String getName() { return name; }
    public void setName(String name) { this.name = name; }
    public String getData() { return data; }
    public void setData(String data) { this.data = data; }
}
