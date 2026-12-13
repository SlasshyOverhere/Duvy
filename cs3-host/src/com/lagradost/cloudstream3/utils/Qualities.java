package com.lagradost.cloudstream3.utils;

public enum Qualities {
    Unknown(0),
    P360(360),
    P480(480),
    P720(720),
    P1080(1080),
    P1440(1440),
    P2160(2160);

    private final int value;

    Qualities(int value) { this.value = value; }

    public int getValue() { return value; }

    public static Qualities fromQualityInt(int quality) {
        for (Qualities q : values()) {
            if (q.value >= quality) return q;
        }
        return P2160;
    }
}
