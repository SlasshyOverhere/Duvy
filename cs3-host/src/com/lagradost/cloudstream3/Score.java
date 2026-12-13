package com.lagradost.cloudstream3;

import java.util.Objects;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/** Score is stored as a percentage (0-100); providers build it via from10/from100. */
public class Score implements Comparable<Score> {
    public static final Companion Companion = new Companion();

    private final int value;

    public Score(int value) {
        this.value = Math.max(0, Math.min(100, value));
    }

    public int getValue() {
        return value;
    }

    @Override public String toString() {
        return value + "%";
    }

    @Override public boolean equals(Object o) {
        return o instanceof Score other && other.value == value;
    }

    @Override public int hashCode() {
        return Objects.hash(value);
    }

    @Override public int compareTo(Score other) {
        return Integer.compare(value, other.value);
    }

    public static final class Companion {
        private static final Pattern NUMBER = Pattern.compile("\\d+(\\.\\d+)?");

        public Score from10(String text) {
            if (text == null) return new Score(0);
            Matcher m = NUMBER.matcher(text);
            if (!m.find()) return new Score(0);
            double v = Double.parseDouble(m.group());
            return new Score((int) Math.round(v * 10));
        }

        public Score from100(Float value) {
            return new Score(value == null ? 0 : Math.round(value));
        }

        public Score from100(Double value) {
            return new Score(value == null ? 0 : (int) Math.round(value));
        }
    }
}
