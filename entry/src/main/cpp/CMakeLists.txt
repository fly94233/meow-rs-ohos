cmake_minimum_required(VERSION 3.16)
project(meow)

add_library(meow SHARED napi_init.cpp)

# Rust 核心的静态库：先跑 native/build-ohos.sh 编出来，放到这里。
# 路径是相对 entry/ 的（cpp 在 entry/src/main/cpp，../../../ 就是 entry/）。
set(MEOW_CORE_LIB ${CMAKE_CURRENT_SOURCE_DIR}/../../../libs/${OHOS_ARCH}/libmeow_ohos_ffi.a)
if(NOT EXISTS ${MEOW_CORE_LIB})
  message(FATAL_ERROR "libmeow_ohos_ffi.a not found: ${MEOW_CORE_LIB}. Run native/build-ohos.sh first.")
endif()

target_link_libraries(meow PUBLIC libace_napi.z.so ${MEOW_CORE_LIB})
