package fun.katube.rust;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.Service;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.os.Build;
import android.os.IBinder;

public final class RecordingService extends Service {
    public static final String CHANNEL_ID = "katube_recording_channel";
    private static final int NOTIF_ID = 4201;

    private static volatile boolean running = false;
    private static volatile Runnable onReadyCallback = null;

    public static void setOnReadyCallback(Runnable cb) {
        onReadyCallback = cb;
        if (running && cb != null) {
            onReadyCallback = null;
            cb.run();
        }
    }

    public static boolean isRunning() {
        return running;
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        ensureChannel();
        Notification notification = buildNotification();
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            startForeground(NOTIF_ID, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION);
        } else {
            startForeground(NOTIF_ID, notification);
        }
        running = true;
        Runnable cb = onReadyCallback;
        onReadyCallback = null;
        if (cb != null) {
            cb.run();
        }
        return START_NOT_STICKY;
    }

    @Override
    public void onDestroy() {
        running = false;
        onReadyCallback = null;
        super.onDestroy();
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }

    private void ensureChannel() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            NotificationManager nm = (NotificationManager) getSystemService(NOTIFICATION_SERVICE);
            if (nm != null && nm.getNotificationChannel(CHANNEL_ID) == null) {
                NotificationChannel ch = new NotificationChannel(
                        CHANNEL_ID,
                        "Rekaman Karaoke",
                        NotificationManager.IMPORTANCE_LOW
                );
                ch.setDescription("Status perekaman audio internal & mikrofon NadiVox");
                nm.createNotificationChannel(ch);
            }
        }
    }

    private Notification buildNotification() {
        Notification.Builder builder = Build.VERSION.SDK_INT >= Build.VERSION_CODES.O
                ? new Notification.Builder(this, CHANNEL_ID)
                : new Notification.Builder(this);
        builder.setContentTitle("NadiVox")
                .setContentText("Sedang merekam suara karaoke...")
                .setSmallIcon(android.R.drawable.ic_btn_speak_now)
                .setOngoing(true);
        return builder.build();
    }
}
