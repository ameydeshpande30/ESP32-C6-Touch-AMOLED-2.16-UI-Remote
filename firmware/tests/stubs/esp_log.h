#pragma once
#include <cstdio>
#define ESP_LOGI(tag, format, ...) std::printf(format "\n", ##__VA_ARGS__)
#define ESP_LOGE(tag, format, ...) std::printf(format "\n", ##__VA_ARGS__)
