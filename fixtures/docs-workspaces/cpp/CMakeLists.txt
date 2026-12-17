cmake_minimum_required(VERSION 3.20)
project(shop CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_EXPORT_COMPILE_COMMANDS ON)

if(MSVC)
    add_compile_options(/W4)
else()
    add_compile_options(-Wall -Wextra)
endif()

add_library(prices src/prices.cpp)
target_include_directories(prices PUBLIC src)

add_executable(shop src/main.cpp)
target_link_libraries(shop PRIVATE prices)

enable_testing()
add_executable(prices_test tests/prices_test.cpp)
target_link_libraries(prices_test PRIVATE prices)
add_test(NAME adds_vat COMMAND prices_test adds_vat)
add_test(NAME totals_a_basket COMMAND prices_test totals_a_basket)
add_test(NAME a_discount_rounds_down COMMAND prices_test a_discount_rounds_down)
