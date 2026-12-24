package fun.katube.rust;

import android.Manifest;
import android.annotation.SuppressLint;
import android.app.Activity;
import android.content.ContentResolver;
import android.content.ContentValues;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.graphics.Color;
import android.media.projection.MediaProjection;
import android.media.projection.MediaProjectionManager;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Environment;
import android.provider.MediaStore;
import android.view.KeyEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.view.WindowManager;
import android.view.inputmethod.InputMethodManager;
import android.webkit.JavascriptInterface;
import android.webkit.WebChromeClient;
import android.webkit.WebResourceRequest;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.FrameLayout;

import org.json.JSONObject;

import java.io.File;
import java.io.FileInputStream;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.Inet4Address;
import java.net.InetAddress;
import java.net.NetworkInterface;
import java.util.Collections;

public class MainActivity extends Activity {
    private static final int SERVER_PORT = 8787;
    private static final int REQ_RECORD_AUDIO = 2001;
    private static final int REQ_MEDIA_PROJECTION = 2002;

    private FrameLayout rootLayout;
    private WebView webView;
    private View customView;
    private WebChromeClient.CustomViewCallback customViewCallback;
    private boolean immersiveEnabled = false;
    private boolean prevImmersiveBeforeVideo = false;
    private volatile boolean textInputActive = false;

    private final AudioRecorderEngine recorder = new AudioRecorderEngine();
    private String pendingRecMode = "mic";
    private String pendingRecPreset = "karaoke";
    private String pendingRecTitle = "";

    public final class AndroidHost {
        @JavascriptInterface
        public void setImmersive(final boolean enable) {
            runOnUiThread(() -> applyImmersive(enable));
        }

        @JavascriptInterface
        public boolean isImmersive() {
            return immersiveEnabled;
        }

        @JavascriptInterface
        public void startRecording(final String mode, final String preset, final String songTitle) {
            runOnUiThread(() -> beginRecordingFlow(mode, preset, songTitle));
        }

        @JavascriptInterface
        public void stopRecording() {
            runOnUiThread(() -> {
                recorder.stop(resultJson -> {
                    stopRecordingService();
                    emitRecordingEvent("finished", resultJson);
                });
            });
        }

        @JavascriptInterface
        public String getRecordingStatusJson() {
            try {
                JSONObject o = new JSONObject();
                o.put("recording", recorder.isRecording());
                o.put("processing", recorder.isProcessing());
                o.put("mode", recorder.getMode());
                o.put("preset", recorder.getPreset());
                o.put("elapsed_sec", recorder.getElapsedSec());
                o.put("level", recorder.getLevel());
                o.put("supports_mix", Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q);
                o.put("captured_internal", recorder.didCaptureInternalAudio());
                return o.toString();
            } catch (Exception e) {
                return "{\"recording\":false,\"processing\":false}";
            }
        }

        @JavascriptInterface
        public String saveRecordingToDownloads(final String id) {
            return exportRecordingToPublicDownloads(id);
        }

        @JavascriptInterface
        public void setTextInputActive(final boolean active) {
            textInputActive = active;
        }

        @JavascriptInterface
        public void hideKeyboard() {
            runOnUiThread(() -> {
                textInputActive = false;
                if (webView != null) {
                    InputMethodManager imm = (InputMethodManager) getSystemService(Context.INPUT_METHOD_SERVICE);
                    if (imm != null) {
                        imm.hideSoftInputFromWindow(webView.getWindowToken(), 0);
                    }
                    webView.requestFocus();
                }
            });
        }

        @JavascriptInterface
        public void finishApp() {
            runOnUiThread(MainActivity.this::finish);
        }
    }

    @SuppressLint("SetJavaScriptEnabled")
    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);

        String lanIp = detectLanIpv4();
        NewPipeSearch.init();
        NativeBridge.startServer(getFilesDir().getAbsolutePath(), lanIp, SERVER_PORT);

        rootLayout = new FrameLayout(this);
        rootLayout.setBackgroundColor(Color.parseColor("#080605"));

        webView = new WebView(this);
        webView.setBackgroundColor(Color.parseColor("#080605"));
        webView.setFocusable(true);
        webView.setFocusableInTouchMode(true);

        WebSettings settings = webView.getSettings();
        settings.setJavaScriptEnabled(true);
        settings.setDomStorageEnabled(true);
        settings.setMediaPlaybackRequiresUserGesture(false);
        settings.setMixedContentMode(WebSettings.MIXED_CONTENT_COMPATIBILITY_MODE);
        settings.setLoadWithOverviewMode(true);
        settings.setUseWideViewPort(true);
        settings.setCacheMode(WebSettings.LOAD_DEFAULT);

        webView.addJavascriptInterface(new AndroidHost(), "AndroidHost");

        webView.setWebViewClient(new WebViewClient() {
            @Override
            public boolean shouldOverrideUrlLoading(WebView view, WebResourceRequest request) {
                Uri uri = request.getUrl();
                String host = uri.getHost();
                if (host == null
                        || host.equals("127.0.0.1")
                        || host.equals("localhost")
                        || host.endsWith("youtube.com")
                        || host.endsWith("youtube-nocookie.com")
                        || host.endsWith("googlevideo.com")
                        || host.endsWith("ytimg.com")
                        || host.endsWith("gstatic.com")
                        || host.endsWith("google.com")) {
                    return false;
                }
                try {
                    startActivity(new Intent(Intent.ACTION_VIEW, uri));
                } catch (Exception ignored) {
                }
                return true;
            }
        });

        webView.setWebChromeClient(new WebChromeClient() {
            @Override
            public void onShowCustomView(View view, CustomViewCallback callback) {
                if (customView != null) {
                    callback.onCustomViewHidden();
                    return;
                }
                prevImmersiveBeforeVideo = immersiveEnabled;
                customView = view;
                customViewCallback = callback;
                webView.setVisibility(View.GONE);
                rootLayout.addView(view, new FrameLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT,
                        ViewGroup.LayoutParams.MATCH_PARENT
                ));
                applyImmersive(true);
            }

            @Override
            public void onHideCustomView() {
                hideFullscreenView();
            }
        });

        rootLayout.addView(webView, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT
        ));
        setContentView(rootLayout);
        webView.requestFocus();

        webView.loadUrl("http://127.0.0.1:" + SERVER_PORT + "/");
    }

    private void beginRecordingFlow(String mode, String preset, String songTitle) {
        pendingRecMode = (mode != null && mode.equals("mix")) ? "mix" : "mic";
        pendingRecPreset = (preset != null && !preset.isEmpty()) ? preset : "karaoke";
        pendingRecTitle = songTitle != null ? songTitle : "";

        if (checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
            requestPermissions(new String[]{Manifest.permission.RECORD_AUDIO}, REQ_RECORD_AUDIO);
            return;
        }
        continueRecordingAfterPermission();
    }

    private void continueRecordingAfterPermission() {
        File recDir = new File(getFilesDir(), "recordings");
        if (pendingRecMode.equals("mix") && Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            startRecordingServiceAndRequestProjection();
            return;
        }
        try {
            recorder.startMic(recDir, pendingRecTitle, pendingRecPreset);
            emitRecordingEvent("started", "{\"mode\":\"mic\",\"preset\":" + JSONObject.quote(pendingRecPreset) + "}");
        } catch (Exception e) {
            emitRecordingEvent("error", "{\"error\":" + JSONObject.quote(safeMsg(e)) + "}");
        }
    }

    private void startRecordingServiceAndRequestProjection() {
        Intent svc = new Intent(this, RecordingService.class);
        RecordingService.setOnReadyCallback(() -> runOnUiThread(() -> {
            MediaProjectionManager mpm = (MediaProjectionManager) getSystemService(MEDIA_PROJECTION_SERVICE);
            if (mpm == null) {
                stopRecordingService();
                emitRecordingEvent("error", "{\"error\":\"MediaProjection tidak tersedia\"}");
                return;
            }
            startActivityForResult(mpm.createScreenCaptureIntent(), REQ_MEDIA_PROJECTION);
        }));
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            startForegroundService(svc);
        } else {
            startService(svc);
        }
    }

    private void stopRecordingService() {
        try {
            stopService(new Intent(this, RecordingService.class));
        } catch (Exception ignored) {
        }
    }

    @Override
    public void onRequestPermissionsResult(int requestCode, String[] permissions, int[] grantResults) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults);
        if (requestCode == REQ_RECORD_AUDIO) {
            if (grantResults.length > 0 && grantResults[0] == PackageManager.PERMISSION_GRANTED) {
                continueRecordingAfterPermission();
            } else {
                emitRecordingEvent("error", "{\"error\":\"Izin mikrofon ditolak\"}");
            }
        }
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        if (requestCode != REQ_MEDIA_PROJECTION) {
            return;
        }
        if (resultCode != RESULT_OK || data == null || Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) {
            stopRecordingService();
            emitRecordingEvent("cancelled", "{\"error\":\"Izin rekam audio internal dibatalkan\"}");
            return;
        }
        try {
            MediaProjectionManager mpm = (MediaProjectionManager) getSystemService(MEDIA_PROJECTION_SERVICE);
            MediaProjection proj = mpm.getMediaProjection(resultCode, data);
            if (proj == null) {
                stopRecordingService();
                emitRecordingEvent("error", "{\"error\":\"Gagal memulai MediaProjection\"}");
                return;
            }
            File recDir = new File(getFilesDir(), "recordings");
            recorder.startMix(recDir, pendingRecTitle, pendingRecPreset, proj);
            emitRecordingEvent("started", "{\"mode\":" + JSONObject.quote(recorder.getMode()) + ",\"preset\":" + JSONObject.quote(pendingRecPreset) + "}");
        } catch (Exception e) {
            stopRecordingService();
            emitRecordingEvent("error", "{\"error\":" + JSONObject.quote(safeMsg(e)) + "}");
        }
    }

    private void emitRecordingEvent(final String type, final String jsonPayload) {
        runOnUiThread(() -> {
            if (webView == null) return;
            String js = "if(window.onRecordingEvent) window.onRecordingEvent("
                    + JSONObject.quote(type) + "," + (jsonPayload != null ? jsonPayload : "{}") + ");";
            webView.evaluateJavascript(js, null);
        });
    }

    private String exportRecordingToPublicDownloads(String id) {
        try {
            String metaJson = NativeBridge.getRecordingPath(id);
            if (metaJson == null || metaJson.isEmpty()) {
                return "{\"ok\":false,\"error\":\"Rekaman tidak ditemukan\"}";
            }
            JSONObject meta = new JSONObject(metaJson);
            File src = new File(meta.getString("path"));
            if (!src.isFile()) {
                return "{\"ok\":false,\"error\":\"File WAV tidak ada\"}";
            }
            String safeName = meta.optString("title", "NadiVox_Rekaman")
                    .replaceAll("[^A-Za-z0-9 _-]", "_")
                    .trim();
            if (safeName.isEmpty()) safeName = "NadiVox_Rekaman";
            String fileName = safeName + ".wav";

            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                ContentResolver resolver = getContentResolver();
                ContentValues values = new ContentValues();
                values.put(MediaStore.Downloads.DISPLAY_NAME, fileName);
                values.put(MediaStore.Downloads.MIME_TYPE, "audio/wav");
                values.put(MediaStore.Downloads.RELATIVE_PATH, Environment.DIRECTORY_DOWNLOADS + "/NadiVox");
                Uri uri = resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values);
                if (uri == null) {
                    return "{\"ok\":false,\"error\":\"Gagal menyimpan ke Downloads\"}";
                }
                try (InputStream in = new FileInputStream(src);
                     OutputStream out = resolver.openOutputStream(uri)) {
                    byte[] buf = new byte[16 * 1024];
                    int n;
                    while ((n = in.read(buf)) != -1) {
                        out.write(buf, 0, n);
                    }
                }
                return new JSONObject()
                        .put("ok", true)
                        .put("location", "Downloads/NadiVox/" + fileName)
                        .toString();
            } else {
                File dir = new File(getExternalFilesDir(Environment.DIRECTORY_MUSIC), "NadiVox");
                if (!dir.exists()) dir.mkdirs();
                File dst = new File(dir, fileName);
                try (InputStream in = new FileInputStream(src);
                     OutputStream out = new java.io.FileOutputStream(dst)) {
                    byte[] buf = new byte[16 * 1024];
                    int n;
                    while ((n = in.read(buf)) != -1) {
                        out.write(buf, 0, n);
                    }
                }
                return new JSONObject()
                        .put("ok", true)
                        .put("location", dst.getAbsolutePath())
                        .toString();
            }
        } catch (Exception e) {
            return "{\"ok\":false,\"error\":" + JSONObject.quote(safeMsg(e)) + "}";
        }
    }

    private static String safeMsg(Throwable t) {
        return (t != null && t.getMessage() != null && !t.getMessage().isEmpty())
                ? t.getMessage()
                : (t != null ? t.getClass().getSimpleName() : "Error");
    }

    @Override
    protected void onResume() {
        super.onResume();
        NativeBridge.updateLanIp(detectLanIpv4());
        if (immersiveEnabled) {
            applyImmersive(true);
        }
        if (webView != null) {
            webView.requestFocus();
        }
    }

    @Override
    public boolean dispatchKeyEvent(KeyEvent event) {
        int keyCode = event.getKeyCode();
        int action = event.getAction();

        if (customView != null) {
            if (keyCode == KeyEvent.KEYCODE_BACK && action == KeyEvent.ACTION_UP) {
                hideFullscreenView();
                return true;
            }
            return super.dispatchKeyEvent(event);
        }

        if (textInputActive) {
            if (keyCode == KeyEvent.KEYCODE_ESCAPE && action == KeyEvent.ACTION_DOWN) {
                dispatchTvKey("back");
                return true;
            }
            return super.dispatchKeyEvent(event);
        }

        if (webView != null) {
            String mapped = mapRemoteKey(keyCode);
            if (mapped != null) {
                if (action == KeyEvent.ACTION_DOWN) {
                    boolean repeatable = mapped.equals("up") || mapped.equals("down")
                            || mapped.equals("left") || mapped.equals("right");
                    if (repeatable || event.getRepeatCount() == 0) {
                        dispatchTvKey(mapped);
                    }
                }
                return true;
            }
        }
        return super.dispatchKeyEvent(event);
    }

    private static String mapRemoteKey(int keyCode) {
        switch (keyCode) {
            case KeyEvent.KEYCODE_DPAD_UP:
                return "up";
            case KeyEvent.KEYCODE_DPAD_DOWN:
                return "down";
            case KeyEvent.KEYCODE_DPAD_LEFT:
                return "left";
            case KeyEvent.KEYCODE_DPAD_RIGHT:
                return "right";
            case KeyEvent.KEYCODE_DPAD_CENTER:
            case KeyEvent.KEYCODE_ENTER:
            case KeyEvent.KEYCODE_NUMPAD_ENTER:
                return "ok";
            case KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE:
                return "media_toggle";
            case KeyEvent.KEYCODE_MEDIA_PLAY:
                return "media_play";
            case KeyEvent.KEYCODE_MEDIA_PAUSE:
                return "media_pause";
            case KeyEvent.KEYCODE_MEDIA_NEXT:
                return "media_next";
            case KeyEvent.KEYCODE_MEDIA_PREVIOUS:
                return "media_prev";
            case KeyEvent.KEYCODE_MEDIA_FAST_FORWARD:
                return "media_ff";
            case KeyEvent.KEYCODE_MEDIA_REWIND:
                return "media_rw";
            case KeyEvent.KEYCODE_SEARCH:
                return "search";
            case KeyEvent.KEYCODE_MENU:
                return "menu";
            default:
                return null;
        }
    }

    private void dispatchTvKey(final String key) {
        if (webView == null) return;
        webView.evaluateJavascript("window.onTvKey && window.onTvKey(" + JSONObject.quote(key) + ");", null);
    }

    private void applyImmersive(boolean enable) {
        immersiveEnabled = enable;
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            WindowInsetsController controller = getWindow().getInsetsController();
            if (controller != null) {
                if (enable) {
                    controller.hide(WindowInsets.Type.statusBars() | WindowInsets.Type.navigationBars());
                    controller.setSystemBarsBehavior(
                            WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
                    );
                } else {
                    controller.show(WindowInsets.Type.statusBars() | WindowInsets.Type.navigationBars());
                }
            }
        } else {
            View decor = getWindow().getDecorView();
            if (enable) {
                decor.setSystemUiVisibility(
                        View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY
                                | View.SYSTEM_UI_FLAG_FULLSCREEN
                                | View.SYSTEM_UI_FLAG_HIDE_NAVIGATION
                                | View.SYSTEM_UI_FLAG_LAYOUT_STABLE
                                | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION
                                | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN
                );
            } else {
                decor.setSystemUiVisibility(View.SYSTEM_UI_FLAG_LAYOUT_STABLE);
            }
        }
    }

    private void hideFullscreenView() {
        if (customView == null) {
            return;
        }
        rootLayout.removeView(customView);
        customView = null;
        if (customViewCallback != null) {
            customViewCallback.onCustomViewHidden();
            customViewCallback = null;
        }
        webView.setVisibility(View.VISIBLE);
        applyImmersive(prevImmersiveBeforeVideo);
    }

    private String detectLanIpv4() {
        try {
            for (NetworkInterface nif : Collections.list(NetworkInterface.getNetworkInterfaces())) {
                if (!nif.isUp() || nif.isLoopback()) {
                    continue;
                }
                for (InetAddress addr : Collections.list(nif.getInetAddresses())) {
                    if (addr instanceof Inet4Address && !addr.isLoopbackAddress() && addr.isSiteLocalAddress()) {
                        return addr.getHostAddress();
                    }
                }
            }
        } catch (Exception ignored) {
        }
        return "127.0.0.1";
    }

    @Override
    public void onBackPressed() {
        if (customView != null) {
            hideFullscreenView();
            return;
        }
        if (webView != null) {
            webView.evaluateJavascript("window.onTvBack ? window.onTvBack() : false", null);
            return;
        }
        super.onBackPressed();
    }

    @Override
    protected void onDestroy() {
        if (recorder.isRecording()) {
            recorder.abort();
        }
        stopRecordingService();
        if (webView != null) {
            webView.destroy();
        }
        super.onDestroy();
    }
}
