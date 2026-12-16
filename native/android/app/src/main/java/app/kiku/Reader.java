package app.kiku;

public final class Reader {
    static { System.loadLibrary("kiku_native"); }
    public static native String read(String text);
    private Reader() {}
}
