cmake_minimum_required(VERSION 3.16)
project(ScoopBridge LANGUAGES CXX)

add_library(scoop_bridge SHARED bridge.cpp)
target_compile_features(scoop_bridge PRIVATE cxx_std_17)
target_compile_options(scoop_bridge PRIVATE -fno-exceptions -fno-rtti -Wno-deprecated-declarations)
target_include_directories(scoop_bridge PRIVATE "${CMAKE_CURRENT_SOURCE_DIR}/../../../.scoop/include")
target_link_libraries(scoop_bridge PUBLIC libace_napi.z.so libdl.a)
