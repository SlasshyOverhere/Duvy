package com.lagradost.cloudstream3.utils;

import com.fasterxml.jackson.databind.json.JsonMapper;

/** JSON helpers providers reach for through the app utils object. */
public final class AppUtils {
    public static final AppUtils INSTANCE = new AppUtils();

    private AppUtils() {}

    public String toJson(Object value) {
        if (value == null) return null;
        try {
            return JsonMapper.builder().build().writeValueAsString(value);
        } catch (Exception e) {
            return null;
        }
    }
}
