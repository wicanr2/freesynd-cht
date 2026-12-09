// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.wicanr2.freesyndcht;

import android.content.ContentResolver;
import android.content.Context;
import android.database.Cursor;
import android.net.Uri;
import android.provider.DocumentsContract;

import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;
import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Set;
import java.util.zip.CRC32;
import java.util.zip.ZipEntry;
import java.util.zip.ZipInputStream;

/**
 * 匯入原版資料（設計文件 8.1 節）。在背景執行緒呼叫。
 *
 * <ol>
 *   <li>從選定位置往下找三層，找到含 {@code HBLK01.DAT}（不分大小寫）的那一層當資料根目錄。</li>
 *   <li>依 APK 內的 {@code ref/original_data.crc} 逐一複製到 {@code import_tmp/}，檔名轉小寫，同時算 CRC32。</li>
 *   <li>全部存在且相符：寫標記檔，刪掉舊的 {@code synd-data/}，把 {@code import_tmp/} 改名為 {@code synd-data/}。
 *       否則刪掉 {@code import_tmp/}，舊資料不動，不做部分匯入。</li>
 * </ol>
 *
 * 檢核與複製在同一趟完成，失敗時丟棄暫存目錄，效果與「全部通過才複製」相同，原版資料只讀一次。
 */
final class DataImporter {
    static final String ANCHOR = "hblk01.dat";
    static final int MAX_DEPTH = 3;

    interface Progress {
        void message(String s);
    }

    static final class Result {
        boolean anchorFound;
        final List<String> missing = new ArrayList<>();
        final List<String> mismatched = new ArrayList<>();
        int copied;

        boolean ok() {
            return anchorFound && missing.isEmpty() && mismatched.isEmpty();
        }
    }

    private DataImporter() {}

    /** 資料夾來源（ACTION_OPEN_DOCUMENT_TREE）。 */
    static Result fromTree(Context c, Uri tree, Progress p) throws IOException {
        ContentResolver cr = c.getContentResolver();
        Map<String, Long> expected = GameFiles.readCrcList(c);
        Result res = new Result();
        Map<String, String> files = findTreeRoot(cr, tree, p);
        if (files == null) {
            return res;
        }
        res.anchorFound = true;
        File tmp = freshTmp(c);
        for (Map.Entry<String, Long> e : expected.entrySet()) {
            String docId = files.get(e.getKey());
            if (docId == null) {
                res.missing.add(e.getKey());
                continue;
            }
            Uri u = DocumentsContract.buildDocumentUriUsingTree(tree, docId);
            try (InputStream in = cr.openInputStream(u)) {
                if (in == null) {
                    res.missing.add(e.getKey());
                    continue;
                }
                check(res, e.getKey(), e.getValue(), copyWithCrc(in, new File(tmp, e.getKey())));
            }
        }
        commit(c, res, tmp, p);
        return res;
    }

    /** 往下找三層，回傳資料根目錄內「小寫檔名 → document id」；找不到回傳 null。 */
    private static Map<String, String> findTreeRoot(ContentResolver cr, Uri tree, Progress p) {
        ArrayDeque<Object[]> queue = new ArrayDeque<>();
        queue.add(new Object[] {DocumentsContract.getTreeDocumentId(tree), 0});
        while (!queue.isEmpty()) {
            Object[] cur = queue.poll();
            String dirId = (String) cur[0];
            int depth = (Integer) cur[1];
            Map<String, String> files = new HashMap<>();
            List<String> dirs = new ArrayList<>();
            Uri children = DocumentsContract.buildChildDocumentsUriUsingTree(tree, dirId);
            String[] cols = {
                DocumentsContract.Document.COLUMN_DOCUMENT_ID,
                DocumentsContract.Document.COLUMN_DISPLAY_NAME,
                DocumentsContract.Document.COLUMN_MIME_TYPE,
            };
            try (Cursor q = cr.query(children, cols, null, null, null)) {
                if (q == null) {
                    continue;
                }
                while (q.moveToNext()) {
                    String id = q.getString(0);
                    String name = q.getString(1);
                    String mime = q.getString(2);
                    if (DocumentsContract.Document.MIME_TYPE_DIR.equals(mime)) {
                        dirs.add(id);
                    } else if (name != null) {
                        files.put(name.toLowerCase(Locale.ROOT), id);
                    }
                }
            }
            if (files.containsKey(ANCHOR)) {
                p.message("資料根目錄：第 " + depth + " 層，" + files.size() + " 個檔案");
                return files;
            }
            if (depth < MAX_DEPTH) {
                for (String d : dirs) {
                    queue.add(new Object[] {d, depth + 1});
                }
            }
        }
        return null;
    }

    /** ZIP 來源（ACTION_OPEN_DOCUMENT）。串流讀兩次：先找資料根目錄，再複製。 */
    static Result fromZip(Context c, Uri zip, Progress p) throws IOException {
        ContentResolver cr = c.getContentResolver();
        Map<String, Long> expected = GameFiles.readCrcList(c);
        Result res = new Result();
        String root = null;
        int rootDepth = Integer.MAX_VALUE;
        try (ZipInputStream zin = openZip(cr, zip)) {
            ZipEntry e;
            while ((e = zin.getNextEntry()) != null) {
                if (e.isDirectory()) {
                    continue;
                }
                String path = e.getName().replace('\\', '/');
                int slash = path.lastIndexOf('/');
                String base = path.substring(slash + 1).toLowerCase(Locale.ROOT);
                String parent = slash < 0 ? "" : path.substring(0, slash + 1);
                int depth = parent.isEmpty() ? 0 : parent.split("/").length;
                if (base.equals(ANCHOR) && depth <= MAX_DEPTH && depth < rootDepth) {
                    root = parent;
                    rootDepth = depth;
                }
            }
        }
        if (root == null) {
            return res;
        }
        res.anchorFound = true;
        p.message("ZIP 內的資料根目錄：" + (root.isEmpty() ? "（最上層）" : root));
        File tmp = freshTmp(c);
        Set<String> seen = new HashSet<>();
        try (ZipInputStream zin = openZip(cr, zip)) {
            ZipEntry e;
            while ((e = zin.getNextEntry()) != null) {
                if (e.isDirectory()) {
                    continue;
                }
                String path = e.getName().replace('\\', '/');
                int slash = path.lastIndexOf('/');
                String parent = slash < 0 ? "" : path.substring(0, slash + 1);
                String base = path.substring(slash + 1).toLowerCase(Locale.ROOT);
                Long crc = expected.get(base);
                if (!parent.equals(root) || crc == null || !seen.add(base)) {
                    continue;
                }
                check(res, base, crc, copyWithCrc(zin, new File(tmp, base)));
            }
        }
        for (String name : expected.keySet()) {
            if (!seen.contains(name)) {
                res.missing.add(name);
            }
        }
        commit(c, res, tmp, p);
        return res;
    }

    private static ZipInputStream openZip(ContentResolver cr, Uri zip) throws IOException {
        InputStream in = cr.openInputStream(zip);
        if (in == null) {
            throw new IOException("無法開啟 " + zip);
        }
        // 沒有 UTF-8 旗標的項目以 ISO-8859-1 解讀檔名，避免 CP437 檔名丟出例外；原版檔名都是 ASCII
        return new ZipInputStream(in, StandardCharsets.ISO_8859_1);
    }

    private static File freshTmp(Context c) throws IOException {
        File tmp = GameFiles.tmpDir(c);
        GameFiles.deleteRecursive(tmp);
        if (!tmp.mkdirs()) {
            throw new IOException("無法建立 " + tmp);
        }
        return tmp;
    }

    /** 複製並回傳 {長度, CRC32}。不關閉 {@code in}（ZIP 串流要繼續讀下一項）。 */
    private static long[] copyWithCrc(InputStream in, File dst) throws IOException {
        CRC32 crc = new CRC32();
        long len = 0;
        try (OutputStream out = new FileOutputStream(dst)) {
            byte[] buf = new byte[65536];
            int n;
            while ((n = in.read(buf)) > 0) {
                crc.update(buf, 0, n);
                out.write(buf, 0, n);
                len += n;
            }
        }
        return new long[] {len, crc.getValue()};
    }

    private static void check(Result res, String name, long expected, long[] lenCrc) {
        // 空檔在 Rust 的 load_original_file_to_mem 視為讀取失敗，這裡同樣不接受
        if (lenCrc[0] == 0 || lenCrc[1] != expected) {
            res.mismatched.add(name);
        } else {
            res.copied++;
        }
    }

    private static void commit(Context c, Result res, File tmp, Progress p) throws IOException {
        if (!res.ok()) {
            GameFiles.deleteRecursive(tmp);
            return;
        }
        try (OutputStream out = new FileOutputStream(new File(tmp, GameFiles.MARKER))) {
            out.write((res.copied + "\n").getBytes(StandardCharsets.UTF_8));
        }
        File data = GameFiles.dataDir(c);
        GameFiles.deleteRecursive(data);
        if (!tmp.renameTo(data)) {
            throw new IOException("無法把 " + tmp + " 改名為 " + data);
        }
        p.message("已複製 " + res.copied + " 個檔案");
    }
}
