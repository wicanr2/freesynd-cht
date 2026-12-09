// ConfigFile 的 oracle：傾印解析結果與寫回全文；型別轉換案例。
#include <cstdio>
#include <cstring>
#include <fstream>
#include <iostream>
#include <sstream>
#include <string>
#include <vector>
#include "fs-utils/io/configfile.h"

struct Peek : ConfigFile {
    Peek() : ConfigFile() {}
    Peek(const std::string &d, const std::string &c, const std::string &s) : ConfigFile() {
        myDelimiter = d;
        myComment = c;
        mySentry = s;
    }
    using ConfigFile::T_as_string;
    using ConfigFile::string_as_T;
    const std::map<std::string, std::string> &contents() const { return myContents; }
    const std::map<std::string, size_t> &lineNumbers() const { return myLineNumbers; }
};

static std::string esc(const std::string &s) {
    std::string o;
    for (unsigned char c : s) {
        if (c == '\n') o += "\\n";
        else if (c == '\r') o += "\\r";
        else if (c == '\t') o += "\\t";
        else if (c == '\\') o += "\\\\";
        else if (c < 0x20 || c == 0x7f) { char b[8]; snprintf(b, sizeof b, "\\x%02x", c); o += b; }
        else o += (char)c;
    }
    return o;
}

static std::string unesc(const std::string &s) {
    std::string o;
    for (size_t i = 0; i < s.size(); i++) {
        if (s[i] != '\\') { o += s[i]; continue; }
        i++;
        if (s[i] == 'n') o += '\n';
        else if (s[i] == 't') o += '\t';
        else if (s[i] == 'r') o += '\r';
        else if (s[i] == '\\') o += '\\';
        else if (s[i] == 'x') { o += (char)std::stoi(s.substr(i + 1, 2), nullptr, 16); i += 2; }
    }
    return o;
}

static void dump(const std::string &path, const std::string &d, const std::string &c, const std::string &s) {
    Peek cf(d, c, s);
    std::ifstream in(path.c_str());
    if (!in) { printf("OPENFAIL\n"); return; }
    in >> cf;
    printf("KEYS %zu\n", cf.contents().size());
    for (const auto &kv : cf.contents()) {
        printf("K[%s] V[%s] L%zu\n", esc(kv.first).c_str(), esc(kv.second).c_str(), cf.lineNumbers().at(kv.first));
    }
    std::ostringstream os;
    os << cf;
    printf("OUT[%s]\n", esc(os.str()).c_str());
}

static void ops(const std::string &path, const std::string &script) {
    Peek cf;
    if (path != "-") {
        std::ifstream in(path.c_str());
        if (!in) { printf("OPENFAIL\n"); return; }
        in >> cf;
    }
    std::ifstream sc(script.c_str());
    std::string line;
    while (std::getline(sc, line)) {
        if (line.empty() || line[0] == '#') continue;
        size_t t1 = line.find('\t');
        std::string op = line.substr(0, t1);
        std::string key = t1 == std::string::npos ? "" : line.substr(t1 + 1);
        std::string val;
        size_t t2 = key.find('\t');
        if (t2 != std::string::npos) { val = unesc(key.substr(t2 + 1)); key = key.substr(0, t2); }
        key = unesc(key);
        if (op == "add_s") cf.add(key, val);
        else if (op == "add_i") cf.add(key, std::stoi(val));
        else if (op == "add_u") cf.add(key, (unsigned)std::stoul(val));
        else if (op == "add_b") cf.add(key, val == "1");
        else if (op == "add_d") cf.add(key, std::stod(val));
        else if (op == "add_f") cf.add(key, std::stof(val));
        else if (op == "remove") cf.remove(key);
        else printf("UNKNOWN %s\n", op.c_str());
    }
    printf("KEYS %zu\n", cf.contents().size());
    for (const auto &kv : cf.contents()) {
        printf("K[%s] V[%s] L%zu\n", esc(kv.first).c_str(), esc(kv.second).c_str(), cf.lineNumbers().at(kv.first));
    }
    std::ostringstream os;
    os << cf;
    printf("OUT[%s]\n", esc(os.str()).c_str());
}

template <class T>
static std::string conv(const std::string &in) {
    return Peek::T_as_string<T>(Peek::string_as_T<T>(in));
}

int main(int argc, char **argv) {
    if (argc >= 3 && !strcmp(argv[1], "dump")) {
        std::string d = "=", c = "#", s = "";
        if (argc >= 6) { d = unesc(argv[3]); c = unesc(argv[4]); s = unesc(argv[5]); }
        dump(argv[2], d, c, s);
        return 0;
    }
    if (argc == 4 && !strcmp(argv[1], "ops")) {
        ops(argv[2], argv[3]);
        return 0;
    }
    if (argc == 3 && !strcmp(argv[1], "typed")) {
        std::ifstream in(argv[2]);
        std::string line;
        while (std::getline(in, line)) {
            if (line.empty() || line[0] == '#') continue;
            size_t tab = line.find('\t');
            std::string ty = line.substr(0, tab);
            std::string input = unesc(line.substr(tab + 1));
            std::string r;
            if (ty == "i16") r = conv<short>(input);
            else if (ty == "i32") r = conv<int>(input);
            else if (ty == "i64") r = conv<long>(input);
            else if (ty == "u16") r = conv<unsigned short>(input);
            else if (ty == "u32") r = conv<unsigned int>(input);
            else if (ty == "u64") r = conv<unsigned long>(input);
            else if (ty == "f32") r = conv<float>(input);
            else if (ty == "f64") r = conv<double>(input);
            else if (ty == "bool") r = conv<bool>(input);
            else { printf("UNKNOWN %s\n", ty.c_str()); continue; }
            printf("%s\t%s\t%s\n", ty.c_str(), esc(input).c_str(), r.c_str());
        }
        return 0;
    }
    return 2;
}
