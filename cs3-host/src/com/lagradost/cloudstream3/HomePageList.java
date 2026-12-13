package com.lagradost.cloudstream3;

import kotlin.jvm.internal.DefaultConstructorMarker;
import java.util.List;

public class HomePageList {
    private String name;
    private List<SearchResponse> list;
    private Boolean hasNext;

    public HomePageList(String name, List<SearchResponse> list, Boolean hasNext) {
        this.name = name;
        this.list = list;
        this.hasNext = hasNext;
    }

    public HomePageList(String name, List<SearchResponse> list, Boolean hasNext,
                        int mask, DefaultConstructorMarker marker) {
        this.name = name;
        this.list = list;
        this.hasNext = (mask & 4) != 0 ? null : hasNext;
    }

    public String getName() { return name; }
    public void setName(String name) { this.name = name; }
    public List<SearchResponse> getList() { return list; }
    public void setList(List<SearchResponse> list) { this.list = list; }
    public Boolean getHasNext() { return hasNext; }
    public void setHasNext(Boolean hasNext) { this.hasNext = hasNext; }
}
