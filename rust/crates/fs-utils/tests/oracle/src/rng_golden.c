/* 輸出 glibc srand/rand 的 golden，格式為 Rust 原始碼。 */
#include <stdio.h>
#include <stdlib.h>
#include <stdint.h>

static void emit(const char *name, unsigned seed) {
    srand(seed);
    printf("pub const %s: [i32; 20] = [", name);
    for (int i = 0; i < 20; i++) printf("%s%d", i ? ", " : "", rand());
    printf("];\n");
}

static void emit_sum(const char *name, unsigned seed, int n) {
    srand(seed);
    uint32_t sum = 0, x = 0;
    for (int i = 0; i < n; i++) { uint32_t v = (uint32_t)rand(); sum += v; x ^= v * 2654435761u + (uint32_t)i; }
    printf("pub const %s: (u32, u32) = (%u, %u);\n", name, sum, x);
}

int main(void) {
    printf("// 由 glibc %s 的 srand/rand 實測產生（freesynd-build 映像）。\n", "2.39");
    emit("GLIBC_RAND_SEED_1", 1);
    emit("GLIBC_RAND_SEED_12345", 12345);
    emit("GLIBC_RAND_SEED_0", 0);
    emit("GLIBC_RAND_SEED_FFFFFFFF", 0xFFFFFFFFu);
    emit("GLIBC_RAND_SEED_80000000", 0x80000000u);
    /* 前 100000 個輸出的和與雜湊式混合，涵蓋環形緩衝繞圈多次 */
    emit_sum("GLIBC_RAND_SUM_SEED_1", 1, 100000);
    emit_sum("GLIBC_RAND_SUM_SEED_12345", 12345, 100000);
    emit_sum("GLIBC_RAND_SUM_SEED_FFFFFFFF", 0xFFFFFFFFu, 100000);
    /* 慣用的 rand() % n 模式 */
    srand(1);
    printf("pub const GLIBC_RAND_MOD100_SEED_1: [i32; 20] = [");
    for (int i = 0; i < 20; i++) printf("%s%d", i ? ", " : "", rand() % 100);
    printf("];\n");
    return 0;
}
