package android.text;

/** StringBuilder-backed text buffer; spans are accepted and ignored. */
public class SpannableStringBuilder implements CharSequence {
    private final StringBuilder builder = new StringBuilder();

    public SpannableStringBuilder() {}

    public SpannableStringBuilder(CharSequence text) {
        if (text != null) builder.append(text);
    }

    public SpannableStringBuilder append(CharSequence text) {
        if (text != null) builder.append(text);
        return this;
    }

    public void setSpan(Object what, int start, int end, int flags) {}

    @Override public int length() { return builder.length(); }
    @Override public char charAt(int index) { return builder.charAt(index); }
    @Override public CharSequence subSequence(int start, int end) { return builder.subSequence(start, end); }
    @Override public String toString() { return builder.toString(); }
}
