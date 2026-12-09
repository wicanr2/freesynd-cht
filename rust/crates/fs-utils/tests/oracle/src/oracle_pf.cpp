// PortableFile 的 oracle：寫出固定的位元組序列；依腳本讀檔並印出每一步的結果與串流狀態。
#include <cmath>
#include <cstdio>
#include <cstring>
#include <fstream>
#include <sstream>
#include <string>
#include <vector>
#include "fs-utils/io/portablefile.h"

using fs_utl::PortableFile;

// 長字串只印頭尾，避免傾印檔過大。
static std::string esc(const std::string &s);
static std::string show(const std::string &s) {
    if (s.size() <= 32) return esc(s);
    return esc(s.substr(0, 16)) + "..." + esc(s.substr(s.size() - 8));
}

static std::string esc(const std::string &s) {
    std::string o;
    for (unsigned char c : s) {
        if (c == '\n') o += "\\n";
        else if (c == '\r') o += "\\r";
        else if (c == '\t') o += "\\t";
        else if (c == '\\') o += "\\\\";
        else if (c < 0x20 || c >= 0x7f) { char b[8]; snprintf(b, sizeof b, "\\x%02x", c); o += b; }
        else o += (char)c;
    }
    return o;
}

static void do_write(const char *path) {
    PortableFile w;
    w.open_to_write(path);
    // 大端序（預設）
    w.write8(0xAB);
    w.write16(0x0102);
    w.write32(0x03040506);
    w.write64(0x0708090A0B0C0D0EULL);
    w.write8b(true);
    w.write8b(false);
    w.write_float(1.5f);
    w.write_double(-2.25);
    w.write_float(std::nanf(""));
    w.write32(0xFFFFFFFFu);
    w.write32(0x80000000u);
    w.write32(0x7FFFFFFFu);
    w.write_string("abc", 6);
    w.write_string("abcdefgh", 4);
    w.write_string("", 3);
    w.write_variable_string("xy", true);
    w.write_variable_string("z", false);
    w.write_zeros(3);
    w.write_string("slot name", 31);
    w.write32(100000000u);
    // 小端序
    w.set_big_endian(false);
    w.write16(0x0102);
    w.write32(0x03040506);
    w.write64(0x0708090A0B0C0D0EULL);
    w.write_float(-0.5f);
    w.write_double(1e-300);
    w.write_string("le", 4);
    // 系統位元組序（x86_64 為小端）
    w.set_system_endian();
    w.write32(0xCAFEBABEu);
    // 大端序：長度超過 256 的字串與零
    w.set_big_endian(true);
    std::string longs(600, 'L');
    w.write_variable_string(longs, true);
    w.write_zeros(300);
    w.write16(0xBEEF);
}

static void do_read(const char *bin, const char *script) {
    PortableFile f;
    f.open_to_read(bin);
    printf("open good=%d\n", f ? 1 : 0);
    std::ifstream sc(script);
    std::string line;
    while (std::getline(sc, line)) {
        if (line.empty() || line[0] == '#') continue;
        std::istringstream ls(line);
        std::string op;
        ls >> op;
        std::ostringstream res;
        if (op == "r8") res << (unsigned)f.read8();
        else if (op == "r16") res << f.read16();
        else if (op == "r32") res << f.read32();
        else if (op == "r64") res << f.read64();
        else if (op == "reads32") res << f.reads32();
        else if (op == "reopen") { f = PortableFile(); f.open_to_read(bin); }
        else if (op == "r8b") res << (f.read8b() ? "true" : "false");
        else if (op == "rf") { float v = f.read_float(); uint32_t b; memcpy(&b, &v, 4); char t[16]; snprintf(t, sizeof t, "%08x", b); res << t; }
        else if (op == "rd") { double v = f.read_double(); uint64_t b; memcpy(&b, &v, 8); char t[24]; snprintf(t, sizeof t, "%016llx", (unsigned long long)b); res << t; }
        else if (op == "rstr") { std::string s = f.read_string(); res << s.size() << ":" << show(s); }
        else if (op == "rstrn") { int n, strip; ls >> n >> strip; std::string s = f.read_string(n, strip != 0); res << s.size() << ":" << show(s); }
        else if (op == "be") f.set_big_endian(true);
        else if (op == "le") f.set_big_endian(false);
        else if (op == "sys") f.set_system_endian();
        else if (op == "seek") { long long n; ls >> n; f.seek(n); }
        else if (op == "skip") { long long n; ls >> n; f.skip(n); }
        else if (op == "rewind") { long long n; ls >> n; f.rewind(n); }
        else if (op == "tell") res << f.offset();
        else { printf("UNKNOWN %s\n", op.c_str()); continue; }
        printf("%s => %s good=%d\n", line.c_str(), res.str().c_str(), f ? 1 : 0);
    }
}

// 寫入模式下的 seek / skip / rewind / offset，以及 open_to_write 對既有檔案的截斷。
static void do_write2(const char *path) {
    {
        PortableFile pre;
        pre.open_to_write(path);
        for (int i = 0; i < 40; i++) pre.write8(0xEE);
    }
    PortableFile w;
    w.open_to_write(path);
    printf("open good=%d\n", w ? 1 : 0);
    for (int i = 0; i < 20; i++) w.write8((uint8_t)i);
    printf("off=%lld good=%d\n", (long long)w.offset(), w ? 1 : 0);
    w.seek(4);
    printf("seek4 off=%lld good=%d\n", (long long)w.offset(), w ? 1 : 0);
    w.write16(0xAABB);
    printf("w16 off=%lld\n", (long long)w.offset());
    w.skip(2);
    w.write8(0x77);
    printf("skip2+w8 off=%lld\n", (long long)w.offset());
    w.rewind(3);
    w.write8(0x55);
    printf("rewind3+w8 off=%lld\n", (long long)w.offset());
    w.seek(30);
    w.write8(0x99);
    printf("seek30+w8 off=%lld good=%d\n", (long long)w.offset(), w ? 1 : 0);
    w.seek(-1);
    printf("seek-1 off=%lld good=%d\n", (long long)w.offset(), w ? 1 : 0);
    w.write8(0x11);
    printf("after fail good=%d\n", w ? 1 : 0);
}

int main(int argc, char **argv) {
    if (argc == 3 && !strcmp(argv[1], "write2")) { do_write2(argv[2]); return 0; }
    if (argc == 3 && !strcmp(argv[1], "write")) { do_write(argv[2]); return 0; }
    if (argc == 4 && !strcmp(argv[1], "read")) { do_read(argv[2], argv[3]); return 0; }
    return 2;
}
