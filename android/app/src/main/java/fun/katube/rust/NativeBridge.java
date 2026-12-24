package fun.katube.rust;

public final class NativeBridge {
    static {
        System.loadLibrary("katube_core");
    }

    private NativeBridge() {}

    public static native String startServer(String filesDir, String lanIp, int port);

    public static native void updateLanIp(String lanIp);

    public static native String getRemoteUrl();

    public static native String finalizeRecording(String rawPcmPath, String songTitle, String mode, String preset);

    public static native String getRecordingPath(String id);
}
