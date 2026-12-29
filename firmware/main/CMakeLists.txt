idf_component_register(
    SRCS "main.cpp" "display.cpp" "../core/schema.cpp" "../core/transfer.cpp"
    INCLUDE_DIRS "." "../core"
    REQUIRES bt nvs_flash esp_timer espressif__cjson example_display
    PRIV_REQUIRES esp_driver_gpio)
target_compile_features(${COMPONENT_LIB} PRIVATE cxx_std_17)
