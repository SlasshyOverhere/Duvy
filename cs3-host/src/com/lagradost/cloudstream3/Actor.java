package com.lagradost.cloudstream3;

import kotlin.jvm.internal.DefaultConstructorMarker;

public class Actor {
    private String name;
    private String image;

    public Actor(String name, String image) {
        this.name = name;
        this.image = image;
    }

    public Actor(String name, String image, int mask, DefaultConstructorMarker marker) {
        this.name = name;
        this.image = (mask & 2) != 0 ? null : image;
    }

    public String getName() { return name; }
    public void setName(String name) { this.name = name; }
    public String getImage() { return image; }
    public void setImage(String image) { this.image = image; }
}
