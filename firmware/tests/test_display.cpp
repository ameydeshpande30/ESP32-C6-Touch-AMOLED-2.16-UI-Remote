#include "../main/display.cpp"
#include <cassert>
#include <fstream>
#include <iostream>
#include <iterator>
#include <string>
#include "test_navigation.hpp"

namespace {
uint16_t pixels[480 * 480]{};
unsigned flushed_pixels{};
alignas(64) uint16_t partial[480 * 20]{};
void flush(lv_display_t *display, const lv_area_t *area, uint8_t *map) {
    flushed_pixels += lv_area_get_size(area);
    const auto *source = reinterpret_cast<const uint16_t *>(map);
    for (int y = area->y1; y <= area->y2; ++y)
        for (int x = area->x1; x <= area->x2; ++x)
            pixels[y * 480 + x] = *source++;
    lv_display_flush_ready(display);
}
}
int example_display_start() {
    auto *display = lv_display_create(480, 480);
    assert(display);
    lv_display_set_color_format(display, LV_COLOR_FORMAT_RGB565);
    lv_display_set_buffers(display, partial, nullptr, sizeof(partial), LV_DISPLAY_RENDER_MODE_PARTIAL);
    lv_display_set_flush_cb(display, flush);
    const auto *buf = lv_display_get_buf_active(display);
    assert(buf && buf->data && buf->data_size == sizeof(partial));
    return ESP_OK;
}
int main(int argc, char **argv) {
    assert(argc == 2 || argc == 3);
    lv_init();
    assert(display_start());
    const auto ready = pixels[116 * 480 + 240];
    lv_tick_inc(1000);
    lv_timer_handler();
    lv_refr_now(nullptr);
    assert(pixels[116 * 480 + 240] != ready && "boot indicator did not pulse");
    assert(display_passkey(123456));
    assert(!pairing.timer && lv_timer_get_paused(screens[current].timer));
    display_hide_passkey();
    assert(!lv_timer_get_paused(screens[current].timer));
    test_navigation();
    if (argc == 3 && !std::strcmp(argv[1], "--clock")) {
        assert(display_sync_clock(14 * 3600 + 35 * 60 + 32));
        pause_current();
        current = navigation::clock;
        show_current();
        lv_refr_now(nullptr);
        std::ofstream output(argv[2], std::ios::binary);
        output.write(reinterpret_cast<const char *>(pixels), sizeof(pixels));
        assert(output.good() && !screens[current].failed);
        return 0;
    }
    for (uint16_t size : {12,16,20,24,32,40,48})
        assert(font(size)->line_height == remote_ui::font_line_height(size));
    for (uint16_t size : {40,48}) {
        remote_ui::Document glyphs{};
        glyphs.background = 0xffffff;
        glyphs.count = 1;
        auto &w = glyphs.widgets[0];
        w.kind = remote_ui::Kind::text;
        w.x = 20; w.y = 20; w.width = 400;
        w.font_size = size; w.height = font(size)->line_height;
        std::strcpy(w.text, "Agyp");
        assert(display_apply(glyphs));
        assert(!screens[current ^ 1].timer);
        uint16_t full[480 * 80];
        std::memcpy(full, pixels, sizeof(full));
        glyphs.widgets[0].height += 8;
        assert(display_apply(glyphs));
        assert(!std::memcmp(full, pixels, sizeof(full)) && "line height clipped descender ink");
        screens[current].document.widgets[0].height = size;
        lv_obj_invalidate(lv_screen_active());
        lv_refr_now(nullptr);
        unsigned lost = 0;
        int first = 480, last = -1;
        for (int y = 0; y < 80; ++y) {
            for (int x = 0; x < 480; ++x) {
                if (full[y * 480 + x] != full[0]) { first = std::min(first, y); last = std::max(last, y); }
                lost += full[y * 480 + x] != pixels[y * 480 + x];
            }
        }
        std::cout << "Agyp font " << size << ": ink y=" << first << ".." << last
                  << ", em-height clipping loses " << lost << " pixels\n";
        assert(lost > 0 && "regression must reproduce old em-height descender clipping");
    }
    std::ifstream input(argv[1]);
    assert(input.good());
    const std::string json{std::istreambuf_iterator<char>(input), {}};
    remote_ui::Document document;
    assert(remote_ui::parse_document(json.data(), json.size(), document));
    for (size_t i = 0; i < document.count; ++i) {
        const auto &w = document.widgets[i];
        if (w.kind != remote_ui::Kind::text) continue;
        const auto *face = font(w.font_size);
        lv_point_t size;
        lv_text_get_size(&size, w.text, face, 0, 0, LV_COORD_MAX, LV_TEXT_FLAG_EXPAND);
        std::cout << w.text << ": font=" << w.font_size << ", line=" << face->line_height
                  << ", baseline=" << face->base_line << ", measured=" << size.x << "x"
                  << size.y << ", box=(" << w.x << "," << w.y << "," << w.width << ","
                  << w.height << ")\n";
        assert(size.x <= w.width && size.y <= w.height);
    }
    assert(display_apply(document));
    lv_tick_inc(100);
    lv_obj_invalidate(lv_screen_active());
    lv_timer_handler();
    lv_refr_now(nullptr);
    assert(lv_obj_get_width(lv_screen_active()) == 480 && lv_obj_get_height(lv_screen_active()) == 480);
    assert(pixels[0] == lv_color_to_u16(lv_color_hex(document.background)));
    assert(pixels[479 * 480] == lv_color_to_u16(lv_color_hex(document.background_end.value_or(document.background))));
    size_t ink = 0;
    for (unsigned y = 0; y < 480; ++y) {
        const uint16_t background = pixels[y * 480];
        if (!document.background_end) assert(background == pixels[0]);
        for (unsigned x = 0; x < 480; ++x) {
            if (pixels[y * 480 + x] == background) continue;
            ++ink;
            bool contained = false;
            for (size_t i = 0; i < document.count; ++i) {
                const auto &w = document.widgets[i];
                contained |= x >= w.x && x < w.x + w.width && y >= w.y && y < w.y + w.height;
            }
            assert(contained && "drawn ink escaped its widget box");
        }
    }
    assert(ink > 0);
    std::cout << "Headless production draw: ink is confined to widget boxes\n";
    if (argc == 3) {
        std::ofstream output(argv[2], std::ios::binary);
        output.write(reinterpret_cast<const char *>(pixels), sizeof(pixels));
        assert(output.good());
        std::cout << "Native LVGL RGB565_LE output: " << argv[2] << "\n";
        return 0;
    }
    for (size_t i = 0; i < document.count; ++i) {
        auto &w = document.widgets[i];
        if (!w.duration_ms) continue;
        auto *timer = screens[current].timer;
        assert(timer);
        const unsigned center = (w.y + w.height / 2) * 480 + w.x + w.width / 4;
        const auto solid = pixels[center];
        flushed_pixels = 0;
        lv_tick_inc(w.duration_ms / 2 - 100);
        lv_timer_handler();
        lv_refr_now(nullptr);
        assert(pixels[center] != solid && "pulse must visibly alter marker pixels");
        if (w.color_end) assert(pixels[center] == lv_color_to_u16(lv_color_hex(*w.color_end)));
        assert(flushed_pixels == unsigned(w.width) * w.height);
        static uint16_t after_pulse[480 * 480];
        std::memcpy(after_pulse, pixels, sizeof(pixels));
        lv_obj_invalidate(lv_screen_active());
        lv_refr_now(nullptr);
        assert(!std::memcmp(after_pulse, pixels, sizeof(pixels)) && "partial redraw differs from full gradient");
        if (w.repeat) {
            lv_tick_inc(w.duration_ms * w.repeat - w.duration_ms / 2);
            lv_timer_handler();
            lv_refr_now(nullptr);
            assert(!screens[current].timer && "finite pulse timer still running");
            assert(pixels[center] == lv_color_to_u16(lv_color_hex(w.color)));
            break;
        }
        lv_tick_inc(w.duration_ms * 100);
        lv_timer_handler();
        assert(screens[current].timer == timer && "continuous pulse stopped");
        assert(display_capture());
        assert(screens[current].timer == timer && !screens[current].motion_frozen);
        const unsigned previous = current;
        w.duration_ms = 0;
        assert(display_apply(document));
        assert(!screens[previous].timer && !screens[current].timer && "replacement leaked pulse timer");
        std::cout << "Continuous pulse changes pixels, survives capture, and stops on replacement\n";
        break;
    }
}
