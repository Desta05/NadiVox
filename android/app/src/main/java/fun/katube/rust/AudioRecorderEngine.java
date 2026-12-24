package fun.katube.rust;

import android.annotation.SuppressLint;
import android.media.AudioAttributes;
import android.media.AudioFormat;
import android.media.AudioPlaybackCaptureConfiguration;
import android.media.AudioRecord;
import android.media.MediaRecorder;
import android.media.projection.MediaProjection;
import android.os.Build;

import java.io.BufferedOutputStream;
import java.io.File;
import java.io.FileOutputStream;
import java.io.OutputStream;
import java.util.concurrent.atomic.AtomicBoolean;

public final class AudioRecorderEngine {
    public static final int SAMPLE_RATE = 44100;
    private static final int CHANNEL_IN = AudioFormat.CHANNEL_IN_MONO;
    private static final int ENCODING = AudioFormat.ENCODING_PCM_16BIT;

    public interface Callback {
        void onFinished(String resultJson);
    }

    private final AtomicBoolean recording = new AtomicBoolean(false);
    private final AtomicBoolean processing = new AtomicBoolean(false);

    private volatile String activeMode = "mic";
    private volatile String activePreset = "karaoke";
    private volatile String activeSongTitle = "";
    private volatile long startedAtMs = 0L;
    private volatile float currentLevel = 0f;
    private volatile boolean capturedInternalAudio = false;

    private File rawPcmFile;
    private AudioRecord micRecord;
    private AudioRecord playbackRecord;
    private MediaProjection mediaProjection;
    private Thread workerThread;
    private Thread playbackThread;
    private final Object ringLock = new Object();
    private short[] playbackRing = new short[SAMPLE_RATE * 2];
    private int ringRead = 0;
    private int ringWrite = 0;
    private int ringCount = 0;

    public boolean isRecording() {
        return recording.get();
    }

    public boolean isProcessing() {
        return processing.get();
    }

    public String getMode() {
        return activeMode;
    }

    public String getPreset() {
        return activePreset;
    }

    public double getElapsedSec() {
        if (!recording.get() || startedAtMs <= 0L) {
            return 0.0;
        }
        return (System.currentTimeMillis() - startedAtMs) / 1000.0;
    }

    public float getLevel() {
        return recording.get() ? currentLevel : 0f;
    }

    public boolean didCaptureInternalAudio() {
        return capturedInternalAudio;
    }

    @SuppressLint("MissingPermission")
    public synchronized void startMic(File recordingsDir, String songTitle, String preset) throws Exception {
        if (recording.get() || processing.get()) {
            throw new IllegalStateException("Perekam sedang aktif");
        }
        prepareStart(recordingsDir, "mic", songTitle, preset);

        int minBuf = AudioRecord.getMinBufferSize(SAMPLE_RATE, CHANNEL_IN, ENCODING);
        int bufBytes = Math.max(minBuf * 2, 8192);
        micRecord = new AudioRecord(
                MediaRecorder.AudioSource.MIC,
                SAMPLE_RATE,
                CHANNEL_IN,
                ENCODING,
                bufBytes
        );
        if (micRecord.getState() != AudioRecord.STATE_INITIALIZED) {
            releaseRecords();
            throw new IllegalStateException("Mikrofon gagal diinisialisasi");
        }

        recording.set(true);
        startedAtMs = System.currentTimeMillis();
        micRecord.startRecording();
        workerThread = new Thread(() -> runLoop(false), "katube-rec-mic");
        workerThread.start();
    }

    @SuppressLint("MissingPermission")
    public synchronized void startMix(
            File recordingsDir,
            String songTitle,
            String preset,
            MediaProjection projection
    ) throws Exception {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) {
            startMic(recordingsDir, songTitle, preset);
            return;
        }
        if (recording.get() || processing.get()) {
            throw new IllegalStateException("Perekam sedang aktif");
        }
        prepareStart(recordingsDir, "mix", songTitle, preset);
        this.mediaProjection = projection;

        int minBuf = AudioRecord.getMinBufferSize(SAMPLE_RATE, CHANNEL_IN, ENCODING);
        int bufBytes = Math.max(minBuf * 2, 8192);

        micRecord = new AudioRecord(
                MediaRecorder.AudioSource.MIC,
                SAMPLE_RATE,
                CHANNEL_IN,
                ENCODING,
                bufBytes
        );
        if (micRecord.getState() != AudioRecord.STATE_INITIALIZED) {
            releaseRecords();
            throw new IllegalStateException("Mikrofon gagal diinisialisasi");
        }

        AudioPlaybackCaptureConfiguration config = new AudioPlaybackCaptureConfiguration.Builder(projection)
                .addMatchingUsage(AudioAttributes.USAGE_MEDIA)
                .addMatchingUsage(AudioAttributes.USAGE_UNKNOWN)
                .build();

        AudioFormat format = new AudioFormat.Builder()
                .setEncoding(ENCODING)
                .setSampleRate(SAMPLE_RATE)
                .setChannelMask(CHANNEL_IN)
                .build();

        playbackRecord = new AudioRecord.Builder()
                .setAudioFormat(format)
                .setBufferSizeInBytes(bufBytes)
                .setAudioPlaybackCaptureConfig(config)
                .build();

        if (playbackRecord.getState() != AudioRecord.STATE_INITIALIZED) {
            // Fallback cleanly to mic-only if device refuses playback capture
            try {
                playbackRecord.release();
            } catch (Exception ignored) {
            }
            playbackRecord = null;
            activeMode = "mic";
        }

        synchronized (ringLock) {
            ringRead = 0;
            ringWrite = 0;
            ringCount = 0;
        }

        recording.set(true);
        startedAtMs = System.currentTimeMillis();
        micRecord.startRecording();
        boolean usePlayback = playbackRecord != null;
        if (usePlayback) {
            playbackRecord.startRecording();
            playbackThread = new Thread(this::runPlaybackCaptureLoop, "katube-rec-playback");
            playbackThread.start();
        }
        workerThread = new Thread(() -> runLoop(usePlayback), "katube-rec-mix");
        workerThread.start();
    }

    private void prepareStart(File recordingsDir, String mode, String songTitle, String preset) {
        if (!recordingsDir.exists()) {
            recordingsDir.mkdirs();
        }
        this.rawPcmFile = new File(recordingsDir, "tmp_" + System.currentTimeMillis() + ".pcm");
        this.activeMode = mode;
        this.activeSongTitle = songTitle != null ? songTitle : "";
        this.activePreset = preset != null ? preset : "karaoke";
        this.currentLevel = 0f;
        this.capturedInternalAudio = false;
    }

    private void runPlaybackCaptureLoop() {
        short[] buf = new short[1024];
        while (recording.get()) {
            AudioRecord rec = playbackRecord;
            if (rec == null) {
                break;
            }
            int read = rec.read(buf, 0, buf.length);
            if (read > 0) {
                synchronized (ringLock) {
                    for (int i = 0; i < read; i++) {
                        short s = buf[i];
                        if (Math.abs(s) > 25) {
                            capturedInternalAudio = true;
                        }
                        if (ringCount >= playbackRing.length) {
                            // Drop oldest sample to prevent lag buildup
                            ringRead = (ringRead + 1) % playbackRing.length;
                            ringCount--;
                        }
                        playbackRing[ringWrite] = s;
                        ringWrite = (ringWrite + 1) % playbackRing.length;
                        ringCount++;
                    }
                }
            }
        }
    }

    private void runLoop(boolean mixPlayback) {
        short[] micBuf = new short[1024];
        byte[] outBytes = new byte[2048];
        try (OutputStream out = new BufferedOutputStream(new FileOutputStream(rawPcmFile), 64 * 1024)) {
            while (recording.get()) {
                AudioRecord rec = micRecord;
                if (rec == null) {
                    break;
                }
                int read = rec.read(micBuf, 0, micBuf.length);
                if (read <= 0) {
                    continue;
                }
                double sumSq = 0.0;
                for (int i = 0; i < read; i++) {
                    int sample = micBuf[i];
                    if (mixPlayback) {
                        int music = 0;
                        synchronized (ringLock) {
                            if (ringCount > 0) {
                                music = playbackRing[ringRead];
                                ringRead = (ringRead + 1) % playbackRing.length;
                                ringCount--;
                            }
                        }
                        sample = Math.round(sample * 1.0f + music * 0.72f);
                        if (sample > 32767) sample = 32767;
                        else if (sample < -32768) sample = -32768;
                    }
                    double norm = sample / 32768.0;
                    sumSq += norm * norm;
                    outBytes[i * 2] = (byte) (sample & 0xFF);
                    outBytes[i * 2 + 1] = (byte) ((sample >> 8) & 0xFF);
                }
                out.write(outBytes, 0, read * 2);
                double rms = Math.sqrt(sumSq / read);
                float level = (float) Math.min(1.0, rms * 3.8);
                currentLevel = currentLevel * 0.55f + level * 0.45f;
            }
            out.flush();
        } catch (Exception ignored) {
        }
    }

    public synchronized void stop(Callback callback) {
        if (!recording.get()) {
            if (callback != null && !processing.get()) {
                callback.onFinished("{\"ok\":false,\"error\":\"Tidak sedang merekam\"}");
            }
            return;
        }
        recording.set(false);
        processing.set(true);
        currentLevel = 0f;

        final Thread w = workerThread;
        final Thread p = playbackThread;
        final File pcm = rawPcmFile;
        final String title = activeSongTitle;
        final String mode = activeMode;
        final String preset = activePreset;
        workerThread = null;
        playbackThread = null;

        new Thread(() -> {
            try {
                if (w != null) w.join(1500);
                if (p != null) p.join(1500);
            } catch (InterruptedException ignored) {
            }
            releaseRecords();

            String resultJson;
            try {
                if (pcm != null && pcm.exists()) {
                    resultJson = NativeBridge.finalizeRecording(pcm.getAbsolutePath(), title, mode, preset);
                } else {
                    resultJson = "{\"ok\":false,\"error\":\"File rekaman sementara tidak ditemukan\"}";
                }
            } catch (Throwable t) {
                resultJson = "{\"ok\":false,\"error\":\"" + escapeJson(t.getMessage()) + "\"}";
            }
            processing.set(false);
            if (callback != null) {
                callback.onFinished(resultJson);
            }
        }, "katube-rec-finalize").start();
    }

    public synchronized void abort() {
        recording.set(false);
        currentLevel = 0f;
        releaseRecords();
        if (rawPcmFile != null && rawPcmFile.exists()) {
            //noinspection ResultOfMethodCallIgnored
            rawPcmFile.delete();
        }
    }

    private void releaseRecords() {
        if (micRecord != null) {
            try { micRecord.stop(); } catch (Exception ignored) {}
            try { micRecord.release(); } catch (Exception ignored) {}
            micRecord = null;
        }
        if (playbackRecord != null) {
            try { playbackRecord.stop(); } catch (Exception ignored) {}
            try { playbackRecord.release(); } catch (Exception ignored) {}
            playbackRecord = null;
        }
        if (mediaProjection != null) {
            try { mediaProjection.stop(); } catch (Exception ignored) {}
            mediaProjection = null;
        }
    }

    private static String escapeJson(String s) {
        if (s == null) return "Error";
        return s.replace("\\", "\\\\").replace("\"", "\\\"").replace("\n", " ");
    }
}
