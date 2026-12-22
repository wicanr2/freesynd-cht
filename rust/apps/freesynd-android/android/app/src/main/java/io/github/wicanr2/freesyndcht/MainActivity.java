// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.wicanr2.freesyndcht;

import android.content.Intent;
import android.os.Build;
import android.os.Bundle;
import android.text.Editable;
import android.text.InputType;
import android.text.TextWatcher;
import android.util.Log;
import android.view.DisplayCutout;
import android.view.HapticFeedbackConstants;
import android.view.KeyEvent;
import android.view.View;
import android.view.WindowInsets;
import android.view.WindowManager;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.EditorInfo;
import android.widget.EditText;
import android.widget.Toast;

import androidx.activity.OnBackPressedCallback;
import androidx.appcompat.app.AlertDialog;
import androidx.core.view.WindowCompat;
import androidx.core.view.WindowInsetsCompat;
import androidx.core.view.WindowInsetsControllerCompat;

import com.google.androidgamesdk.GameActivity;

import java.io.IOException;

/**
 * 遊戲畫面。GameActivity 依 manifest 的 {@code android.app.lib_name} 載入 libfreesynd.so，Rust 的
 * {@code android_main} 在另一條執行緒執行遊戲迴圈（設計文件 9.9 節）。
 *
 * <p>Rust 呼叫本類別的 {@link #promptText}、{@link #haptic}、{@link #toast}、{@link #reimportData}，
 * 呼叫端是遊戲迴圈執行緒，這裡一律切到 UI 執行緒。本類別以 native 方法把對話框結果、安全區、返回鍵交回 Rust，
 * Rust 端只放進佇列，由遊戲迴圈每幀取出。
 *
 * <p>winit 一個行程只能建一次事件迴圈，Activity 銷毀後不能再接新的 Activity。{ #onDestroy} 通知 Rust 結束
 * 迴圈與行程，下次啟動是新行程。
 */
public class MainActivity extends GameActivity {
    private static final String TAG = "freesynd";

    private native void nativeOnTextPromptResult(int requestId, String text);

    private native void nativeOnInsets(int left, int top, int right, int bottom);

    private native void nativeOnBackPressed();

    private native void nativeOnDestroy();

    private final int[] lastInsets = {-1, -1, -1, -1};

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        // 必須在 super.onCreate 之前：super.onCreate 載入 Rust 程式庫並啟動 android_main，
        // Rust 端一開始就讀這些檔案
        try {
            GameFiles.installAssets(this);
        } catch (IOException e) {
            Log.e(TAG, "複製 APK 資料失敗", e);
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            WindowManager.LayoutParams lp = getWindow().getAttributes();
            lp.layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
            getWindow().setAttributes(lp);
        }
        super.onCreate(savedInstanceState);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        WindowCompat.setDecorFitsSystemWindows(getWindow(), false);
        hideSystemBars();

        // Android 13 起返回鍵改走 OnBackInvokedCallback，不再送 KEYCODE_BACK；androidx 的分派器兩種都接
        getOnBackPressedDispatcher().addCallback(this, new OnBackPressedCallback(true) {
            @Override
            public void handleOnBackPressed() {
                nativeOnBackPressed();
            }
        });

        // 安全區：只取瀏海（display cutout），沉浸模式下系統列隱藏，不計入（設計文件 4.4 節）
        View decor = getWindow().getDecorView();
        decor.getViewTreeObserver().addOnGlobalLayoutListener(this::reportInsets);
    }

    @Override
    protected void onDestroy() {
        // 必須在 super.onDestroy 之前：super 會送出 APP_CMD_DESTROY 並等 Rust 端處理，Rust 端處理完就看這個旗標
        nativeOnDestroy();
        super.onDestroy();
    }

    private void hideSystemBars() {
        WindowInsetsControllerCompat c = WindowCompat.getInsetsController(getWindow(), getWindow().getDecorView());
        c.setSystemBarsBehavior(WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE);
        c.hide(WindowInsetsCompat.Type.systemBars());
    }

    @Override
    public void onWindowFocusChanged(boolean hasFocus) {
        super.onWindowFocusChanged(hasFocus);
        if (hasFocus) {
            hideSystemBars();
            reportInsets();
        }
    }

    private void reportInsets() {
        int l = 0, t = 0, r = 0, b = 0;
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            WindowInsets wi = getWindow().getDecorView().getRootWindowInsets();
            DisplayCutout cut = wi == null ? null : wi.getDisplayCutout();
            if (cut != null) {
                l = cut.getSafeInsetLeft();
                t = cut.getSafeInsetTop();
                r = cut.getSafeInsetRight();
                b = cut.getSafeInsetBottom();
            }
        }
        if (l == lastInsets[0] && t == lastInsets[1] && r == lastInsets[2] && b == lastInsets[3]) {
            return;
        }
        lastInsets[0] = l;
        lastInsets[1] = t;
        lastInsets[2] = r;
        lastInsets[3] = b;
        Log.i(TAG, "安全區 inset：" + l + "," + t + "," + r + "," + b);
        nativeOnInsets(l, t, r, b);
    }

    /** Android 12 以前的返回鍵事件先到這裡；GameActivity 會把按鍵轉給原生端，這裡先攔下交給分派器。 */
    @Override
    public boolean dispatchKeyEvent(KeyEvent event) {
        if (event.getKeyCode() == KeyEvent.KEYCODE_BACK) {
            if (event.getAction() == KeyEvent.ACTION_UP && !event.isCanceled()) {
                getOnBackPressedDispatcher().onBackPressed();
            }
            return true;
        }
        return super.dispatchKeyEvent(event);
    }

    // ---- Rust 呼叫（遊戲迴圈執行緒） ----

    /**
     * 內容超過 {@code maxBytes} 個 UTF-8 位元組就從尾端刪字。組字中不動：注音符號一個 3 位元組，
     * 這時刪會打斷組字，等輸入法送出選好的字再檢查。
     */
    private static final class ByteLimit implements TextWatcher {
        private final int maxBytes;

        ByteLimit(int maxBytes) {
            this.maxBytes = maxBytes;
        }

        @Override
        public void beforeTextChanged(CharSequence s, int start, int count, int after) {}

        @Override
        public void onTextChanged(CharSequence s, int start, int before, int count) {}

        @Override
        public void afterTextChanged(Editable s) {
            if (BaseInputConnection.getComposingSpanStart(s) >= 0) {
                return;
            }
            int end = 0;
            int used = 0;
            while (end < s.length()) {
                int cp = Character.codePointAt(s, end);
                used += cp < 0x80 ? 1 : cp < 0x800 ? 2 : cp < 0x10000 ? 3 : 4;
                if (used > maxBytes) {
                    break;
                }
                end += Character.charCount(cp);
            }
            if (end < s.length()) {
                s.delete(end, s.length());
            }
        }
    }

    /**
     * 輸入對話框。確定送回文字，取消或按返回送回 null。每個對話框只回一次。
     * {@code maxBytes} 是存檔欄位的位元組數，0 表示不限。
     */
    public void promptText(int requestId, String title, String initial, int maxBytes) {
        runOnUiThread(() -> {
            EditText edit = new EditText(this);
            edit.setInputType(InputType.TYPE_CLASS_TEXT);
            edit.setSingleLine(true);
            // 不加 IME_FLAG_NO_EXTRACT_UI：手機橫放時鍵盤上方只剩約四分之一高，對話框放不下，
            // 讓輸入法改用全螢幕編輯框（提示文字即標題）
            edit.setImeOptions(EditorInfo.IME_ACTION_DONE);
            edit.setHint(title);
            if (maxBytes > 0) {
                edit.addTextChangedListener(new ByteLimit(maxBytes));
            }
            edit.setText(initial);
            edit.setSelection(edit.getText().length());
            boolean[] answered = {false};
            AlertDialog dlg = new AlertDialog.Builder(this)
                    .setTitle(title)
                    .setView(edit)
                    .setPositiveButton(R.string.prompt_ok, (d, w) -> {
                        answered[0] = true;
                        nativeOnTextPromptResult(requestId, edit.getText().toString());
                    })
                    .setNegativeButton(R.string.prompt_cancel, (d, w) -> {
                        answered[0] = true;
                        nativeOnTextPromptResult(requestId, null);
                    })
                    .create();
            dlg.setOnDismissListener(d -> {
                if (!answered[0]) {
                    answered[0] = true;
                    nativeOnTextPromptResult(requestId, null);
                }
                hideSystemBars();
            });
            edit.setOnEditorActionListener((v, actionId, ev) -> {
                if (actionId == EditorInfo.IME_ACTION_DONE && !answered[0]) {
                    answered[0] = true;
                    nativeOnTextPromptResult(requestId, edit.getText().toString());
                    dlg.dismiss();
                    return true;
                }
                return false;
            });
            if (dlg.getWindow() != null) {
                dlg.getWindow().setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_STATE_ALWAYS_VISIBLE);
            }
            dlg.show();
            edit.requestFocus();
        });
    }

    /** App 的語言，BCP 47 標記以逗號分隔。Android 13 起的單一 App 語言設定只反映在這裡。 */
    public String localeTags() {
        return getResources().getConfiguration().getLocales().toLanguageTags();
    }

    /** 震動：0 長按成立，1 切換。用 View.performHapticFeedback，不需權限。 */
    public void haptic(int kind) {
        runOnUiThread(() -> getWindow().getDecorView().performHapticFeedback(
                kind == 0 ? HapticFeedbackConstants.LONG_PRESS : HapticFeedbackConstants.KEYBOARD_TAP));
    }

    /** 輸入結果有字型沒有的字，已略過。 */
    public void toast(int dropped) {
        runOnUiThread(() -> Toast.makeText(this, getString(R.string.toast_dropped, dropped), Toast.LENGTH_SHORT).show());
    }

    /** 原版資料或設定無法使用：清除匯入標記，回到匯入畫面。Rust 端隨後結束行程。 */
    public void reimportData() {
        GameFiles.clearMarker(this);
        runOnUiThread(() -> {
            Intent i = new Intent(this, ImportActivity.class);
            i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_CLEAR_TASK);
            startActivity(i);
            finish();
        });
    }
}
