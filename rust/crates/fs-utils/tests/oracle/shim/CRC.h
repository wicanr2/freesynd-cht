// 僅供 oracle 編譯用的 CRCpp 替身：CRC::Calculate(data, n, CRC::CRC_32()) 以 zlib crc32 實作。
#pragma once
#include <cstddef>
#include <cstdint>
#include <zlib.h>
namespace CRC {
struct CRC_32_T {};
inline CRC_32_T CRC_32() { return {}; }
inline uint32_t Calculate(const void *data, size_t n, const CRC_32_T &) {
    return (uint32_t)crc32(0L, (const Bytef *)data, (uInt)n);
}
}
