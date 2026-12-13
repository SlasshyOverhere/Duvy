package com.lagradost.cloudstream3;

import java.util.List;

public class HomePageResponse {
    private List<HomePageList> lists;
    private Boolean hasNext;

    public HomePageResponse(List<HomePageList> lists, Boolean hasNext) {
        this.lists = lists;
        this.hasNext = hasNext;
    }

    public List<HomePageList> getLists() { return lists; }
    public void setLists(List<HomePageList> lists) { this.lists = lists; }
    public Boolean getHasNext() { return hasNext; }
    public void setHasNext(Boolean hasNext) { this.hasNext = hasNext; }
}
