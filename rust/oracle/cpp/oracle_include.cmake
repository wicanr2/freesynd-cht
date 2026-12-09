# SPDX-License-Identifier: GPL-3.0-or-later
#
# 以 -DCMAKE_PROJECT_FreeSynd_INCLUDE=<本檔> 傳給 C++ 參考版的頂層 CMakeLists.txt。
# project(FreeSynd) 執行完會 include 本檔，這時把 dump 工具加進建置。
# ORACLE_CPP_DIR 由 build-cpp.sh 傳入，指向 rust/oracle/cpp。
if(NOT ORACLE_CPP_DIR)
    message(FATAL_ERROR "需要 -DORACLE_CPP_DIR=<rust/oracle/cpp>")
endif()
add_subdirectory(${ORACLE_CPP_DIR} ${CMAKE_BINARY_DIR}/oracle)
