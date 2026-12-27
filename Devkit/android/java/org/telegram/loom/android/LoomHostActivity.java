package org.telegram.loom.android;

import android.content.ActivityNotFoundException;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageInfo;
import android.content.pm.PackageManager;
import android.content.res.Configuration;
import android.graphics.Color;
import android.graphics.Insets;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.view.SurfaceView;
import android.view.View;
import android.view.ViewGroup;
import android.view.Window;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.view.inputmethod.InputMethodManager;
import android.widget.FrameLayout;

public class LoomHostActivity extends LoomActivity {
    private static final int LIGHT_BACKGROUND = 0xFFFFFFFF;
    private static final int DARK_BACKGROUND = 0xFF1C1C1E;

    private FrameLayout frame;
    private ClipboardManager clipboard;
    private volatile boolean attached = false;
    private volatile int[] state = new int[6];

    private static native void nativeHostChanged(int[] state);
    private static native void nativeMemoryAsked();

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        clipboard = (ClipboardManager) getSystemService(Context.CLIPBOARD_SERVICE);
        Window window = getWindow();
        window.takeSurface(null);
        window.setStatusBarColor(Color.TRANSPARENT);
        window.setNavigationBarColor(Color.TRANSPARENT);
        if (Build.VERSION.SDK_INT >= 29) {
            window.setStatusBarContrastEnforced(false);
            window.setNavigationBarContrastEnforced(false);
        }
        if (Build.VERSION.SDK_INT >= 30) {
            window.setDecorFitsSystemWindows(false);
        }
        frame = new FrameLayout(this);
        SurfaceView surface = new SurfaceView(this);
        surface.getHolder().addCallback(this);
        frame.addView(surface, new FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        frame.setOnApplyWindowInsetsListener((view, insets) -> {
            place(insets);
            return insets;
        });
        addContentView(frame, new ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        noteSystemAppearance();
    }

    @Override
    public void onConfigurationChanged(Configuration configuration) {
        super.onConfigurationChanged(configuration);
        noteSystemAppearance();
    }

    @Override
    public void onTrimMemory(int level) {
        super.onTrimMemory(level);
        if (attached && level != TRIM_MEMORY_UI_HIDDEN) {
            nativeMemoryAsked();
        }
    }

    private void place(WindowInsets insets) {
        int left;
        int top;
        int right;
        int bottom;
        if (Build.VERSION.SDK_INT >= 30) {
            Insets bars = insets.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout() | WindowInsets.Type.ime());
            left = bars.left;
            top = bars.top;
            right = bars.right;
            bottom = bars.bottom;
        } else {
            left = insets.getSystemWindowInsetLeft();
            top = insets.getSystemWindowInsetTop();
            right = insets.getSystemWindowInsetRight();
            bottom = insets.getSystemWindowInsetBottom();
        }
        frame.setPadding(left, top, right, 0);
        publish(left, top, right, bottom, state[4]);
    }

    private void noteSystemAppearance() {
        boolean dark = (getResources().getConfiguration().uiMode & Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES;
        int[] last = state;
        publish(last[0], last[1], last[2], last[3], dark ? 1 : 0);
        if (!hasChrome) {
            applyChrome(dark ? DARK_BACKGROUND : LIGHT_BACKGROUND);
        }
    }

    private boolean hasChrome = false;

    public void setChromeColor(int color) {
        runOnUiThread(() -> applyChrome(color));
    }

    @SuppressWarnings("deprecation")
    private void applyChrome(int color) {
        hasChrome = true;
        int opaque = 0xFF000000 | (color >>> 8);
        frame.setBackgroundColor(opaque);
        boolean dark = Color.red(opaque) * 0.299f + Color.green(opaque) * 0.587f + Color.blue(opaque) * 0.114f <= 128;
        View decor = getWindow().getDecorView();
        if (Build.VERSION.SDK_INT >= 30) {
            int bars = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS | WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS;
            decor.getWindowInsetsController().setSystemBarsAppearance(dark ? 0 : bars, bars);
        } else {
            int layout = View.SYSTEM_UI_FLAG_LAYOUT_STABLE | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION;
            int bars = View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR | View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR;
            decor.setSystemUiVisibility(dark ? layout : layout | bars);
        }
    }

    @SuppressWarnings("deprecation")
    private void publish(int left, int top, int right, int bottom, int dark) {
        int refresh = Math.round(getWindowManager().getDefaultDisplay().getRefreshRate() * 1000);
        state = new int[] {left, top, right, bottom, dark, refresh};
        if (attached) {
            nativeHostChanged(state);
        }
    }

    @Override
    protected boolean backHidesKeyboard() {
        return super.backHidesKeyboard() && (Build.VERSION.SDK_INT < 30 || isSoftKeyboardVisible());
    }

    public int[] attachHost() {
        attached = true;
        return state;
    }

    public String installStamp() {
        try {
            PackageInfo info = getPackageManager().getPackageInfo(getPackageName(), 0);
            return info.getLongVersionCode() + "-" + info.lastUpdateTime;
        } catch (PackageManager.NameNotFoundException e) {
            return "";
        }
    }

    public String cachePath() {
        return getCacheDir().getAbsolutePath();
    }

    public String readClipboard() {
        ClipData clip = clipboard.getPrimaryClip();
        if (clip == null || clip.getItemCount() == 0) {
            return "";
        }
        CharSequence text = clip.getItemAt(0).getText();
        return text != null ? text.toString() : "";
    }

    public void writeClipboard(String text) {
        runOnUiThread(() -> clipboard.setPrimaryClip(ClipData.newPlainText("", text)));
    }

    public void openLink(String link) {
        runOnUiThread(() -> {
            try {
                startActivity(new Intent(Intent.ACTION_VIEW, Uri.parse(link)));
            } catch (ActivityNotFoundException e) {
                android.util.Log.w("Telegram", "no app opens this link");
            }
        });
    }

    public void leave() {
        runOnUiThread(() -> moveTaskToBack(true));
    }

    public void end() {
        finishAndRemoveTask();
    }

    public void restart() {
        startActivity(Intent.makeRestartActivityTask(getComponentName()));
    }

    public void showKeyboard(boolean visible) {
        runOnUiThread(() -> {
            View input = getInputView();
            InputMethodManager keyboard = (InputMethodManager) getSystemService(Context.INPUT_METHOD_SERVICE);
            if (visible && getActiveSession() != 0) {
                input.requestFocus();
                keyboard.showSoftInput(input, 0);
            } else if (!visible) {
                keyboard.hideSoftInputFromWindow(input.getWindowToken(), 0);
            }
        });
    }
}
