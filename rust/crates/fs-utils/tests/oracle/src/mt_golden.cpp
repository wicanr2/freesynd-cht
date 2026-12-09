// 輸出 std::mt19937 與 std::uniform_int_distribution 的 golden，格式為 Rust 原始碼。
#include <cstdio>
#include <cstdint>
#include <climits>
#include <random>

static void emit_mt(const char *name, std::mt19937 g) {
    printf("pub const %s: [u32; 20] = [", name);
    for (int i = 0; i < 20; i++) printf("%s%u", i ? ", " : "", (unsigned)g());
    printf("];\n");
}

static void emit_mt_sum(const char *name, std::mt19937 g, int n) {
    uint32_t sum = 0, x = 0;
    for (int i = 0; i < n; i++) { uint32_t v = (uint32_t)g(); sum += v; x ^= v * 2654435761u + (uint32_t)i; }
    printf("pub const %s: (u32, u32) = (%u, %u);\n", name, sum, x);
}

// 以統一格式輸出：(a, b, 前 20 個輸出, 100000 個輸出的和與混合)
template <class T>
static void row(unsigned seed, T a, T b) {
    std::mt19937 g(seed);
    std::uniform_int_distribution<T> d(a, b);
    printf("    (%uu32, %lld, %lld, [", seed, (long long)a, (long long)b);
    for (int i = 0; i < 20; i++) printf("%s%lld", i ? ", " : "", (long long)d(g));
    uint64_t sum = 0, x = 0;
    for (int i = 0; i < 100000; i++) { uint64_t v = (uint64_t)(int64_t)d(g); sum += v; x ^= v * 0x9E3779B97F4A7C15ull + (uint64_t)i; }
    printf("], %lluu64, %lluu64),\n", (unsigned long long)sum, (unsigned long long)x);
}

template <class T>
static void rowu(unsigned seed, T a, T b) {
    std::mt19937 g(seed);
    std::uniform_int_distribution<T> d(a, b);
    printf("    (%uu32, %lluu64, %lluu64, [", seed, (unsigned long long)a, (unsigned long long)b);
    for (int i = 0; i < 20; i++) printf("%s%lluu64", i ? ", " : "", (unsigned long long)d(g));
    uint64_t sum = 0, x = 0;
    for (int i = 0; i < 100000; i++) { uint64_t v = (uint64_t)d(g); sum += v; x ^= v * 0x9E3779B97F4A7C15ull + (uint64_t)i; }
    printf("], %lluu64, %lluu64),\n", (unsigned long long)sum, (unsigned long long)x);
}

int main() {
    printf("// 由 libstdc++ (GCC %d.%d.%d) 的 std::mt19937 與 std::uniform_int_distribution 實測產生。\n",
           __GNUC__, __GNUC_MINOR__, __GNUC_PATCHLEVEL__);
    emit_mt("MT19937_DEFAULT", std::mt19937());
    emit_mt("MT19937_SEED_1", std::mt19937(1));
    emit_mt("MT19937_SEED_12345", std::mt19937(12345));
    emit_mt("MT19937_SEED_FFFFFFFF", std::mt19937(0xFFFFFFFFu));
    emit_mt_sum("MT19937_SUM_SEED_12345", std::mt19937(12345), 100000);
    // 第 10000 個輸出，標準保證 default seed 為 4123659995
    { std::mt19937 g; uint32_t v = 0; for (int i = 0; i < 10000; i++) v = g(); printf("pub const MT19937_DEFAULT_10000TH: u32 = %u;\n", v); }

    printf("/// (種子, a, b, 前 20 個輸出, 之後 100000 個輸出的和與混合)，result_type 為 int。\n");
    printf("pub const UNIFORM_INT_CASES: &[(u32, i64, i64, [i64; 20], u64, u64)] = &[\n");
    row<int>(12345, 0, 9);
    row<int>(12345, 1, 6);
    row<int>(12345, 0, 99);
    row<int>(12345, 0, 255);
    row<int>(12345, -5, 5);
    row<int>(12345, 0, 1);
    row<int>(12345, 3, 3);
    row<int>(12345, 0, 65535);
    row<int>(12345, 0, 1000000007);
    row<int>(12345, 0, INT_MAX);
    row<int>(12345, INT_MIN, INT_MAX);
    row<int>(12345, INT_MIN, -1);
    row<int>(12345, -1000000000, 2000000000);
    row<int>(777, 0, 6);
    printf("];\n");

    printf("/// (種子, a, b, 前 20 個輸出, 之後 100000 個輸出的和與混合)，result_type 為 size_t。\n");
    printf("pub const UNIFORM_USIZE_CASES: &[(u32, u64, u64, [u64; 20], u64, u64)] = &[\n");
    rowu<size_t>(12345, 0, 7);
    rowu<size_t>(12345, 0, 243);
    rowu<size_t>(12345, 0, 0xFFFFFFFEull);
    rowu<size_t>(12345, 0, 0xFFFFFFFFull);
    rowu<size_t>(12345, 0, 0x100000000ull);
    rowu<size_t>(12345, 0, 1ull << 40);
    rowu<size_t>(12345, 5, (1ull << 63) + 12345);
    rowu<size_t>(12345, 0, ~0ull);
    printf("];\n");
    return 0;
}
