# SPDX-License-Identifier: GPL-3.0-or-later
#
# dump 工具。不單獨使用：由 oracle_include.cmake 在 C++ 參考版的頂層專案內 add_subdirectory 進來，
# 這樣可以直接連結參考版自己的 Freesynd::Kernel、Freesynd::Engine 與 Freesynd::Utils 目標。
# 原始碼樹只套 patches/ 的對拍補丁（亂數種子），由 build-cpp.sh 處理。

add_executable(oracle_dump
    oracle_main.cpp
    dump_palettes.cpp
    dump_sprites.cpp
    dump_tiles.cpp
    dump_animations.cpp
    dump_logos.cpp
    dump_fli.cpp
    dump_sounds.cpp
    dump_kernel.cpp)

# 頂層專案的 CMAKE_CXX_STANDARD 在 project() 之後才設，這裡自己指定
set_target_properties(oracle_dump PROPERTIES CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON CXX_EXTENSIONS OFF)

target_link_libraries(oracle_dump PRIVATE Freesynd::Kernel Freesynd::Engine Freesynd::Utils)
