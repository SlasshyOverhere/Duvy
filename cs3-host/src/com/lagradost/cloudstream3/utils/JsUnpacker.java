package com.lagradost.cloudstream3.utils;

import java.util.*;
import java.util.regex.*;

/**
 * Dean Edwards packer unpacker, rewritten from the format description:
 * packed code keeps its dictionary in the trailing call arguments.
 */
public class JsUnpacker {
    private static final Pattern PACKED = Pattern.compile(
        "(?s)eval\\s*\\(\\s*function\\s*\\(\\s*([A-Za-z0-9_$]+)\\s*,\\s*([A-Za-z0-9_$]+)\\s*,\\s*"
            + "([A-Za-z0-9_$]+)\\s*,\\s*([^)]+)\\)\\s*\\{.*?\\}\\s*\\(\\s*'([^']*)'\\s*,\\s*(\\d+)\\s*,\\s*(\\d+)\\s*,\\s*'([^']*)'\\s*\\.split\\s*\\(\\s*'(\\|)'\\s*\\)"
    );

    private final String packed;

    public JsUnpacker(String packed) {
        this.packed = packed == null ? "" : packed;
    }

    public String unpack() {
        Matcher m = PACKED.matcher(packed);
        if (!m.find()) return packed;
        String payload = decodeEscapes(m.group(5));
        int radix = Integer.parseInt(m.group(6));
        List<String> dict = new ArrayList<>(Arrays.asList(m.group(8).split("\\|", -1)));
        // Replace whole-word tokens with dictionary entries, longest radix tokens first.
        Pattern word = Pattern.compile("\\b[0-9A-Za-z]+\\b");
        Matcher words = word.matcher(payload);
        StringBuilder out = new StringBuilder();
        while (words.find()) {
            String token = words.group();
            String replacement = token;
            try {
                int index = Integer.parseInt(token, radix);
                if (index >= 0 && index < dict.size() && !dict.get(index).isEmpty()) {
                    replacement = dict.get(index);
                }
            } catch (NumberFormatException ignored) {
                // keep token
            }
            words.appendReplacement(out, Matcher.quoteReplacement(replacement));
        }
        words.appendTail(out);
        return out.toString();
    }

    private static String decodeEscapes(String s) {
        StringBuilder out = new StringBuilder();
        for (int i = 0; i < s.length(); i++) {
            char c = s.charAt(i);
            if (c == '\\' && i + 1 < s.length()) {
                char n = s.charAt(++i);
                switch (n) {
                    case 'n' -> out.append('\n');
                    case 'r' -> out.append('\r');
                    case 't' -> out.append('\t');
                    default -> out.append(n);
                }
            } else {
                out.append(c);
            }
        }
        return out.toString();
    }
}
