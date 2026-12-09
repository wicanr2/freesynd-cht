// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.wicanr2.freesyndcht;

import android.content.Intent;
import android.net.Uri;
import android.os.Bundle;
import android.util.Log;
import android.view.ViewGroup;
import android.widget.Button;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

import androidx.activity.result.ActivityResultLauncher;
import androidx.activity.result.contract.ActivityResultContracts;
import androidx.appcompat.app.AppCompatActivity;

import java.util.List;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

/**
 * 啟動畫面。已匯入原版資料就直接轉到 {@link MainActivity}，否則顯示匯入畫面（設計文件 8.1 節）。
 * 在獨立的 {@code :import} 行程執行，不載入 Rust 程式庫。
 */
public class ImportActivity extends AppCompatActivity {
    private static final String TAG = "freesynd";

    private final ExecutorService worker = Executors.newSingleThreadExecutor();
    private TextView status;
    private Button pickDir;
    private Button pickZip;
    private ActivityResultLauncher<Uri> treeLauncher;
    private ActivityResultLauncher<String[]> zipLauncher;

    private interface Job {
        DataImporter.Result run() throws Exception;
    }

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        if (GameFiles.isImported(this)) {
            startGame();
            return;
        }
        treeLauncher = registerForActivityResult(new ActivityResultContracts.OpenDocumentTree(), uri -> {
            if (uri != null) {
                runImport(() -> DataImporter.fromTree(this, uri, this::post));
            }
        });
        zipLauncher = registerForActivityResult(new ActivityResultContracts.OpenDocument(), uri -> {
            if (uri != null) {
                runImport(() -> DataImporter.fromZip(this, uri, this::post));
            }
        });
        setContentView(buildUi());
    }

    @Override
    protected void onDestroy() {
        worker.shutdownNow();
        super.onDestroy();
    }

    private ScrollView buildUi() {
        int pad = (int) (16 * getResources().getDisplayMetrics().density);
        LinearLayout col = new LinearLayout(this);
        col.setOrientation(LinearLayout.VERTICAL);
        col.setPadding(pad, pad, pad, pad);

        TextView title = new TextView(this);
        title.setText(R.string.import_title);
        title.setTextSize(24);
        col.addView(title);

        TextView help = new TextView(this);
        help.setText(R.string.import_help);
        help.setPadding(0, pad, 0, pad);
        col.addView(help);

        LinearLayout row = new LinearLayout(this);
        row.setOrientation(LinearLayout.HORIZONTAL);
        pickDir = new Button(this);
        pickDir.setText(R.string.import_pick_dir);
        pickDir.setOnClickListener(v -> treeLauncher.launch(null));
        row.addView(pickDir);
        pickZip = new Button(this);
        pickZip.setText(R.string.import_pick_zip);
        pickZip.setOnClickListener(v -> zipLauncher.launch(new String[] {
            "application/zip", "application/x-zip-compressed", "application/octet-stream",
        }));
        row.addView(pickZip);
        col.addView(row);

        status = new TextView(this);
        status.setPadding(0, pad, 0, 0);
        status.setTextIsSelectable(true);
        col.addView(status);

        ScrollView sv = new ScrollView(this);
        sv.addView(col, new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        return sv;
    }

    private void post(String msg) {
        Log.i(TAG, "匯入：" + msg);
        runOnUiThread(() -> status.append(msg + "\n"));
    }

    private void setBusy(boolean busy) {
        pickDir.setEnabled(!busy);
        pickZip.setEnabled(!busy);
    }

    private void runImport(Job job) {
        status.setText(R.string.import_working);
        status.append("\n");
        setBusy(true);
        worker.execute(() -> {
            DataImporter.Result r;
            try {
                r = job.run();
            } catch (Exception e) {
                Log.e(TAG, "匯入失敗", e);
                post(getString(R.string.import_error, String.valueOf(e.getMessage())));
                runOnUiThread(() -> setBusy(false));
                return;
            }
            DataImporter.Result res = r;
            runOnUiThread(() -> finishImport(res));
        });
    }

    private void finishImport(DataImporter.Result r) {
        setBusy(false);
        if (r.ok()) {
            post(getString(R.string.import_ok));
            startGame();
            return;
        }
        if (!r.anchorFound) {
            post(getString(R.string.import_not_found));
            return;
        }
        report(R.string.import_missing, r.missing);
        report(R.string.import_mismatch, r.mismatched);
    }

    private void report(int fmt, List<String> names) {
        if (names.isEmpty()) {
            return;
        }
        StringBuilder sb = new StringBuilder(getString(fmt, names.size()));
        for (String n : names) {
            sb.append('\n').append("  ").append(n);
        }
        post(sb.toString());
    }

    private void startGame() {
        Intent i = new Intent(this, MainActivity.class);
        i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_CLEAR_TASK);
        startActivity(i);
        finish();
    }
}
