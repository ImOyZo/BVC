package id.bvc.mobile;

import android.app.Activity;
import android.app.AlertDialog;
import android.app.PendingIntent;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageInstaller;
import android.os.Build;
import android.os.SystemClock;
import android.util.Log;
import android.widget.Toast;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.HttpURLConnection;
import java.net.URL;
import org.json.JSONObject;

/**
 * Offers a newer release when the app is opened. Android only installs it if it is signed with the
 * same key as this app. As a receiver, it hears from Android how the installation goes.
 */
public class Updater extends BroadcastReceiver {

    private static final long CHECK_EVERY = 60 * 60 * 1000;
    private static long lastCheck = -CHECK_EVERY;

    /** Look for a release, at most once an hour and never during a call. */
    static void check(Activity activity) {
        // Only released apps have the address, see scripts/patch-android.mjs.
        String address = activity.getString(R.string.update_url);
        long now = SystemClock.elapsedRealtime();
        if (address.isEmpty() || CallService.running || now - lastCheck < CHECK_EVERY) return;
        lastCheck = now;
        new Thread(() -> {
            try {
                JSONObject release = new JSONObject(new String(read(address), "UTF-8"));
                String version = release.getString("version");
                String apk = release.getString("android");
                String installed = activity.getPackageManager().getPackageInfo(activity.getPackageName(), 0).versionName;
                if (isNewer(version, installed)) activity.runOnUiThread(() -> ask(activity, version, apk));
            } catch (Exception e) {
                Log.w("BVC", "Could not check for updates", e);
            }
        }).start();
    }

    /** Compare versions like 0.10.0 and 0.9.1 number by number. */
    static boolean isNewer(String version, String installed) {
        String[] a = version.split("\\.");
        String[] b = installed.split("\\.");
        for (int i = 0; i < 3; i++) {
            int difference = Integer.parseInt(a[i]) - Integer.parseInt(b[i]);
            if (difference != 0) return difference > 0;
        }
        return false;
    }

    private static void ask(Activity activity, String version, String apk) {
        if (CallService.running || activity.isFinishing() || activity.isDestroyed()) return;
        new AlertDialog.Builder(activity)
            .setTitle("BVC " + version + " is available")
            .setMessage("The app closes to install it. Open it again afterwards.")
            .setNegativeButton("Later", null)
            .setPositiveButton("Update", (dialog, button) -> {
                say(activity, "Downloading the update…");
                new Thread(() -> {
                    try {
                        install(activity.getApplicationContext(), read(apk));
                    } catch (Exception e) {
                        Log.w("BVC", "Could not update", e);
                        activity.runOnUiThread(() -> say(activity, "Could not download the update"));
                    }
                }).start();
            })
            .show();
    }

    private static void install(Context context, byte[] apk) throws IOException {
        PackageInstaller installer = context.getPackageManager().getPackageInstaller();
        PackageInstaller.SessionParams params =
            new PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL);
        params.setAppPackageName(context.getPackageName());
        // After the first update, Android 12 and newer don't have to ask again.
        if (Build.VERSION.SDK_INT >= 31) {
            params.setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_NOT_REQUIRED);
        }
        int id = installer.createSession(params);
        try (PackageInstaller.Session session = installer.openSession(id)) {
            try (OutputStream out = session.openWrite("bvc.apk", 0, apk.length)) {
                out.write(apk);
                session.fsync(out);
            }
            // Android adds the result to this intent, so it has to be mutable.
            int flags = PendingIntent.FLAG_UPDATE_CURRENT | (Build.VERSION.SDK_INT >= 31 ? PendingIntent.FLAG_MUTABLE : 0);
            Intent result = new Intent(context, Updater.class);
            session.commit(PendingIntent.getBroadcast(context, id, result, flags).getIntentSender());
        }
    }

    @Override
    public void onReceive(Context context, Intent intent) {
        int status = intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE);
        if (status == PackageInstaller.STATUS_PENDING_USER_ACTION) {
            Intent confirm = intent.getParcelableExtra(Intent.EXTRA_INTENT);
            context.startActivity(confirm.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
        } else if (status != PackageInstaller.STATUS_SUCCESS && status != PackageInstaller.STATUS_FAILURE_ABORTED) {
            Log.w("BVC", "Update failed: " + intent.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE));
            say(context, "Could not install the update");
        }
    }

    private static byte[] read(String address) throws IOException {
        HttpURLConnection connection = (HttpURLConnection) new URL(address).openConnection();
        connection.setConnectTimeout(10000);
        connection.setReadTimeout(20000);
        try (InputStream in = connection.getInputStream()) {
            ByteArrayOutputStream out = new ByteArrayOutputStream();
            byte[] buffer = new byte[64 * 1024];
            for (int n; (n = in.read(buffer)) > 0; ) out.write(buffer, 0, n);
            return out.toByteArray();
        } finally {
            connection.disconnect();
        }
    }

    private static void say(Context context, String text) {
        Toast.makeText(context, text, Toast.LENGTH_LONG).show();
    }
}
