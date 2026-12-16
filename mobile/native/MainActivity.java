package id.bvc.mobile;

import android.os.Bundle;
import com.getcapacitor.BridgeActivity;

public class MainActivity extends BridgeActivity {
    @Override
    public void onCreate(Bundle savedInstanceState) {
        registerPlugin(CallPlugin.class);
        super.onCreate(savedInstanceState);
    }

    /** The app was opened, or the user came back to it. */
    @Override
    public void onStart() {
        super.onStart();
        Updater.check(this);
    }
}
