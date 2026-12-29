package app.kotobar;

public final class Reader {
    static { System.loadLibrary("kotobar_native"); }
    public static native String read(String text);
    private Reader() {}
}
