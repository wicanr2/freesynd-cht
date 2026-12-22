// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.wicanr2.freesyndcht;

import android.content.Context;
import android.content.res.AssetManager;

import java.io.BufferedReader;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.InputStreamReader;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;

/**
 * 私有空間的檔案配置（設計文件 8.2 節），根目錄是 {@link Context#getFilesDir()}，即 Rust 端的
 * {@code AndroidApp::internal_data_path()}。
 *
 * <ul>
 *   <li>{@code fonts/}、{@code lang/}、{@code ref/}、{@code cursors/}：APK 內的 FreeSynd 資料，
 *       版本戳記不同時由 {@link #installAssets} 重新複製。</li>
 *   <li>{@code synd-data/}：匯入的原版資料，檔名小寫。含 {@link #MARKER} 才算匯入完成。完整版 APK
 *       （android-apk.sh --with-data）的 assets 內已有檢核過的 {@code synd-data/}，由 {@link #installAssets}
 *       複製，標記檔最後寫。</li>
 *   <li>{@code import_tmp/}：匯入中的暫存目錄，完成後整個改名為 {@code synd-data/}。</li>
 *   <li>{@code save/}、{@code user.conf}、{@code touch.toml}、{@code game.log}：由 Rust 端讀寫。</li>
 * </ul>
 */
final class GameFiles {
    static final String DATA_DIR = "synd-data";
    static final String TMP_DIR = "import_tmp";
    /** 檢核通過的標記檔，放在 synd-data/ 內。 */
    static final String MARKER = "fsr-verified";
    /** APK 資料的版本戳記與檔案清單，由 rust/packaging/android-apk.sh 產生。 */
    static final String ASSET_STAMP = "fsr-assets.stamp";
    static final String ASSET_LIST = "fsr-assets.list";
    static final String CRC_LIST = "ref/original_data.crc";

    private GameFiles() {}

    static File dataDir(Context c) {
        return new File(c.getFilesDir(), DATA_DIR);
    }

    static File tmpDir(Context c) {
        return new File(c.getFilesDir(), TMP_DIR);
    }

    static boolean isImported(Context c) {
        return new File(dataDir(c), MARKER).isFile();
    }

    /** APK 內附原版資料時的標記檔路徑（assets 內）。 */
    static final String BUNDLED_MARKER = DATA_DIR + "/" + MARKER;

    /** APK 是否內附已檢核的原版資料（完整版）。 */
    static boolean hasBundledData(Context c) {
        try (InputStream in = c.getAssets().open(BUNDLED_MARKER)) {
            return true;
        } catch (IOException e) {
            return false;
        }
    }

    /** 清除匯入完成標記，下次啟動回到匯入畫面。 */
    static void clearMarker(Context c) {
        //noinspection ResultOfMethodCallIgnored
        new File(dataDir(c), MARKER).delete();
    }

    static void deleteRecursive(File f) {
        File[] children = f.listFiles();
        if (children != null) {
            for (File ch : children) {
                deleteRecursive(ch);
            }
        }
        //noinspection ResultOfMethodCallIgnored
        f.delete();
    }

    /** 讀 APK 內的 CRC 清單：小寫檔名 → CRC32。格式同 Rust 的 {@code check_original_data}。 */
    static Map<String, Long> readCrcList(Context c) throws IOException {
        Map<String, Long> out = new LinkedHashMap<>();
        try (BufferedReader r = new BufferedReader(
                new InputStreamReader(c.getAssets().open(CRC_LIST), StandardCharsets.UTF_8))) {
            String line;
            while ((line = r.readLine()) != null) {
                line = line.trim();
                if (line.isEmpty() || line.startsWith("#") || line.startsWith(";")) {
                    continue;
                }
                int sp = line.indexOf(' ');
                if (sp <= 0) {
                    continue;
                }
                String name = line.substring(0, sp).toLowerCase(Locale.ROOT);
                long crc = Long.parseLong(line.substring(sp + 1).trim(), 16);
                out.put(name, crc);
            }
        }
        return out;
    }

    private static String readAssetText(AssetManager am, String name) throws IOException {
        try (InputStream in = am.open(name)) {
            return new String(readAll(in), StandardCharsets.UTF_8);
        }
    }

    private static byte[] readAll(InputStream in) throws IOException {
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        byte[] buf = new byte[16384];
        int n;
        while ((n = in.read(buf)) > 0) {
            bo.write(buf, 0, n);
        }
        return bo.toByteArray();
    }

    /**
     * 把 APK 內的 FreeSynd 資料複製到私有空間。私有空間的戳記與 APK 相同時不做事。
     * 每個檔先寫暫存檔再改名，戳記最後寫，中途中斷下次會重來。
     */
    static void installAssets(Context c) throws IOException {
        AssetManager am = c.getAssets();
        String stamp = readAssetText(am, ASSET_STAMP).trim();
        File root = c.getFilesDir();
        File local = new File(root, ASSET_STAMP);
        if (local.isFile()) {
            try (InputStream in = new java.io.FileInputStream(local)) {
                if (new String(readAll(in), StandardCharsets.UTF_8).trim().equals(stamp)) {
                    return;
                }
            }
        }
        List<String> rels = new ArrayList<>();
        boolean bundledMarker = false;
        for (String rel : readAssetText(am, ASSET_LIST).split("\n")) {
            rel = rel.trim();
            if (rel.isEmpty() || rel.contains("..")) {
                continue;
            }
            // 內附原版資料的標記檔放最後，中途中斷時 isImported 不會在資料不全時成立
            if (rel.equals(BUNDLED_MARKER)) {
                bundledMarker = true;
            } else {
                rels.add(rel);
            }
        }
        if (bundledMarker) {
            rels.add(BUNDLED_MARKER);
        }
        for (String rel : rels) {
            File dst = new File(root, rel);
            File parent = dst.getParentFile();
            if (parent != null && !parent.isDirectory() && !parent.mkdirs()) {
                throw new IOException("無法建立目錄 " + parent);
            }
            File tmp = new File(dst.getPath() + ".tmp");
            try (InputStream in = am.open(rel); OutputStream out = new FileOutputStream(tmp)) {
                byte[] buf = new byte[16384];
                int n;
                while ((n = in.read(buf)) > 0) {
                    out.write(buf, 0, n);
                }
            }
            if (!tmp.renameTo(dst)) {
                throw new IOException("無法寫入 " + dst);
            }
        }
        try (OutputStream out = new FileOutputStream(local)) {
            out.write(stamp.getBytes(StandardCharsets.UTF_8));
        }
    }
}
