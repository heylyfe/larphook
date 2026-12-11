cmake_minimum_required(VERSION 3.20)
project(larphook_native_example LANGUAGES CXX)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)

add_library(larphook_native_example SHARED plugin.cpp)
target_include_directories(larphook_native_example PRIVATE
    "${CMAKE_CURRENT_SOURCE_DIR}/../../sdk/include")

if(MSVC)
    target_compile_options(larphook_native_example PRIVATE /W4 /permissive-)
endif()
