package id.bvc.mobile;

import android.Manifest;
import android.content.Intent;
import android.os.Build;
import android.webkit.WebView;
import com.getcapacitor.PermissionState;
import com.getcapacitor.Plugin;
import com.getcapacitor.PluginCall;
import com.getcapacitor.PluginMethod;
import com.getcapacitor.WebViewListener;
import com.getcapacitor.annotation.CapacitorPlugin;
import com.getcapacitor.annotation.Permission;
import com.getcapacitor.annotation.PermissionCallback;

/** Lets the web client say that a call started: `Capacitor.Plugins.Call.start()`. */
@CapacitorPlugin(
    name = "Call",
    permissions = @Permission(alias = "notification", strings = { Manifest.permission.POST_NOTIFICATIONS })
)
public class CallPlugin extends Plugin {

    @Override
    public void load() {
        // Leaving a call always opens another page, so the web client doesn't have to say so.
        getBridge().addWebViewListener(new WebViewListener() {
            @Override
            public void onPageStarted(WebView webView) {
                stopCall();
            }
        });
    }

    @Override
    protected void handleOnDestroy() {
        stopCall();
    }

    @PluginMethod
    public void start(PluginCall call) {
        startCall();
        // Since Android 13 the notification is hidden until it is allowed. The call works either way.
        if (Build.VERSION.SDK_INT >= 33 && getPermissionState("notification") != PermissionState.GRANTED) {
            requestPermissionForAlias("notification", call, "notificationAnswered");
        } else {
            call.resolve();
        }
    }

    @PermissionCallback
    private void notificationAnswered(PluginCall call) {
        startCall(); // shows the notification if it is allowed now
        call.resolve();
    }

    private void startCall() {
        getContext().startService(new Intent(getContext(), CallService.class));
    }

    private void stopCall() {
        getContext().stopService(new Intent(getContext(), CallService.class));
    }
}
