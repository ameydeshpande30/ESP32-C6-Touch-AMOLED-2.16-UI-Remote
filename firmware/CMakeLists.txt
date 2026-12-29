cmake_minimum_required(VERSION 3.22)
list(APPEND EXTRA_COMPONENT_DIRS "${CMAKE_CURRENT_LIST_DIR}/vendor/example_display")
include($ENV{IDF_PATH}/tools/cmake/project.cmake)
project(c6_remote_ui)
if(IDF_VERSION_MAJOR GREATER_EQUAL 6)
    idf_component_get_property(lvgl_lib lvgl__lvgl COMPONENT_LIB)
    target_compile_options(${lvgl_lib} PRIVATE -Wno-error=attributes)
endif()
# IDF 6.1.1/GCC 15 warns about a sorting branch unreachable with a one-bond store.
idf_component_get_property(bt_lib bt COMPONENT_LIB)
set_property(SOURCE
    "$ENV{IDF_PATH}/components/bt/host/nimble/nimble/nimble/host/store/config/src/ble_store_nvs.c"
    TARGET_DIRECTORY ${bt_lib}
    APPEND PROPERTY COMPILE_OPTIONS -Wno-error=array-bounds)
