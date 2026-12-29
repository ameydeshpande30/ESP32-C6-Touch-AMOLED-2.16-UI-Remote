#include "remote_ui.hpp"
#include "../main/pairing_key.hpp"
#include "cJSON.h"
#include <algorithm>
#include <cassert>
#include <cstdlib>
#include <fstream>
#include <iostream>
#include <iterator>
#include <string>
#include <vector>

using namespace remote_ui;
const std::string empty = R"({"version":1,"background":"#012abc","widgets":[]})";
bool valid(const std::string &json) { Document d; return parse_document(json.data(), json.size(), d); }
std::string screen(const std::string &widget) {
    return R"({"version":1,"background":"#000000","widgets":[)" + widget + "]}";
}
std::string replace(std::string s, const std::string &from, const std::string &to) {
    const size_t pos = s.find(from); assert(pos != std::string::npos);
    s.replace(pos, from.size(), to); return s;
}
std::vector<uint8_t> frame(uint8_t op, uint32_t id, uint16_t arg, const std::string &payload = "") {
    std::vector<uint8_t> bytes{1, op, uint8_t(id), uint8_t(id >> 8), uint8_t(id >> 16),
                               uint8_t(id >> 24), uint8_t(arg), uint8_t(arg >> 8)};
    bytes.insert(bytes.end(), payload.begin(), payload.end()); return bytes;
}
struct Application {
    unsigned called{};
    bool fail{};
    std::string displayed = "old";
};
Error apply(const char *p, size_t n, void *ctx) {
    auto &app = *static_cast<Application *>(ctx);
    ++app.called;
    Document d;
    if (!parse_document(p, n, d)) return Error::schema;
    if (app.fail) return Error::render;
    app.displayed.assign(p, n); return Error::ok;
}
Status send(Transfer &t, Application &app, const std::vector<uint8_t> &f, uint64_t now = 0) {
    return t.frame(f.data(), f.size(), now, apply, &app);
}
Status upload(Transfer &t, Application &app, uint32_t id, const std::string &json) {
    auto s = send(t, app, frame(1, id, json.size()));
    assert(s.state == State::receiving && s.received == 0);
    for (size_t i = 0; i < json.size(); i += 12) {
        s = send(t, app, frame(2, id, i, json.substr(i, 12)));
        assert(s.state == State::receiving && s.received == std::min(i + 12, json.size()));
    }
    return send(t, app, frame(3, id, 0));
}
void schema_tests() {
    assert(valid(empty));
    const auto named = replace(empty, "[]", R"([],"app":{"id":"a-b_12345678","lifetime":"timed","seconds":86400})");
    Document app;
    assert(parse_document(named.data(), named.size(), app));
    assert(app.app.lifetime == Lifetime::timed && app.app.seconds == 86400);
    for (const auto *value : {"0", "86401", "1.0", "null", "\"5\"", "true"})
        assert(!valid(replace(named, "86400", value)));
    const auto no_seconds = replace(named, ",\"seconds\":86400", "");
    assert(!valid(no_seconds));
    for (const auto *life : {"persistent", "activity"}) {
        assert(valid(replace(no_seconds, "timed", life)));
        assert(!valid(replace(named, "timed", life)));
    }
    assert(!valid(replace(named, "86400", "1,\"seconds\":1")));
    assert(!valid(replace(named, "timed", "forever")));
    const std::string remove = R"({"version":1,"remove":"agent"})";
    assert(parse_document(remove.data(), remove.size(), app) && app.app.removal());
    for (const auto *bad : {"", "1", "A", "a!", "_a", "a123456789012", "a\\u00e9"}) {
        assert(!valid(replace(remove, "agent", bad)));
        assert(!valid(replace(named, "a-b_12345678", bad)));
    }
    assert(!valid(replace(empty, "[]", R"([],"remove":"agent")")));
    const auto gradient = replace(empty, "[]", R"([],"background_end":"#Aa0012")");
    assert(valid(gradient));
    assert(!valid(replace(gradient, "\"#Aa0012\"", "null")));
    assert(!valid(replace(gradient, "#Aa0012", "#Aa001g")));
    assert(!valid(replace(gradient, "[]", R"([],"background_end":"#abcdef")")));
    const std::string text = R"({"type":"text","x":0,"y":0,"width":480,"height":16,"text":"hello","color":"#ffffff"})";
    const std::string rect = R"({"type":"rect","x":479,"y":479,"width":1,"height":1,"color":"#123456"})";
    const std::string progress = R"({"type":"progress","x":0,"y":0,"width":480,"height":480,"value":100,"color":"#ff0000","track":"#000000"})";
    assert(valid(screen(text))); assert(valid(screen(rect))); assert(valid(screen(progress)));
    assert(valid(screen(replace(text, "hello", ""))));
    assert(valid(screen(replace(text, "hello", std::string(128, '~')))));
    assert(!valid(screen(replace(text, "hello", std::string(129, '~')))));
    assert(!valid(screen(replace(text, "hello", "\\n"))));
    assert(!valid(screen(replace(text, "hello", "\\u007f"))));
    assert(!valid(screen(replace(text, "hello", "café"))));
    assert(!valid(screen(replace(text, "hello", "\\u00e9"))));
    assert(!valid(screen(replace(text, "hello", "\\u0000hidden"))));
    assert(valid(screen(replace(text, "hello", "\\u0041"))));
    assert(!valid(screen(replace(text, "\"height\":16", "\"height\":15"))));
    assert(!valid(screen(replace(rect, "\"width\":1", "\"width\":2"))));
    assert(!valid(screen(replace(rect, "\"height\":1", "\"height\":0"))));
    assert(!valid(screen(replace(rect, "\"x\":479", "\"x\":480"))));
    assert(!valid(screen(replace(rect, "\"y\":479", "\"y\":-1"))));
    assert(!valid(screen(replace(rect, "\"x\":479", "\"x\":true"))));
    assert(!valid(screen(replace(rect, "\"x\":479", "\"x\":1.0"))));
    assert(!valid(screen(replace(rect, "\"x\":479", "\"x\":1e0"))));
    assert(!valid(screen(replace(rect, "\"x\":479", "\"x\":-0"))));
    assert(!valid(screen(replace(rect, "\"x\":479", "\"x\":01"))));
    assert(!valid(screen(replace(rect, "\"x\":479", "\"x\":65536"))));
    assert(!valid(screen(replace(rect, "#123456", "#GG0000"))));
    assert(!valid(screen(replace(rect, "#123456", "#1234567"))));
    assert(!valid(screen(replace(progress, "\"value\":100", "\"value\":101"))));
    assert(!valid(screen(replace(progress, "\"value\":100", "\"value\":-1"))));
    assert(!valid(screen(replace(progress, "\"value\":100", "\"value\":false"))));
    assert(valid(screen(replace(progress, "\"value\":100", "\"value\":0"))));
    assert(!valid(replace(empty, "\"version\":1", "\"version\":2")));
    assert(!valid(replace(empty, "\"version\":1", "\"version\":1,\"version\":1")));
    assert(!valid(replace(empty, "\"version\":1", "\"version\":1,\"versio\\u006e\":1")));
    assert(!valid(replace(empty, "\"version\":1", "\"version\":1,\"unknown\":0")));
    assert(!valid(screen(replace(rect, "\"x\":479", "\"x\":479,\"x\":479"))));
    assert(!valid(screen(replace(rect, "\"rect\"", "\"circle\""))));
    assert(!valid(empty + " garbage")); assert(!valid(empty + "{}"));
    assert(valid(empty + " \r\n\t"));
    assert(!valid(replace(empty, "\"version\":1", "\"version\":\v1")));
    assert(!valid(std::string(8193, ' ')));
    assert(!valid("{")); assert(!valid("[]"));
    assert(!valid(replace(empty, "[]", "[[[[[[[[[]]]]]]]]]")));
    std::string nul = empty; nul.insert(12, 1, '\0');
    assert(!valid(nul));
    std::string widgets;
    for (int i = 0; i < 24; ++i) { if (i) widgets += ","; widgets += rect; }
    assert(valid(screen(widgets)));
    assert(!valid(screen(widgets + "," + rect)));
    Document unchanged; unchanged.background = 0xfedcba;
    assert(!parse_document("{}", 2, unchanged) && unchanged.background == 0xfedcba);
    cJSON_Hooks hooks{};
    hooks.malloc_fn = [](size_t) -> void * { return nullptr; };
    hooks.free_fn = std::free;
    cJSON_InitHooks(&hooks);
    assert(!valid(empty));
    cJSON_InitHooks(nullptr);
}
void transfer_tests() {
    Transfer t; Application app;
    auto list = [&](const std::vector<uint8_t> &f) {
        return t.frame(f.data(), f.size(), 0, apply, &app, nullptr,
                       [](unsigned index, AppReply &bytes) { bytes[7] = 3; return index == 3; });
    };
    assert(list(frame(6, 0x12345678, 3)).state == State::applied);
    assert((t.reply() == AppReply{1, 6, 0x78, 0x56, 0x34, 0x12, 3, 3}));
    t.disconnect();
    assert(!t.reply());
    assert(list(frame(6, 1, 4)).error == Error::malformed);
    assert(list(frame(6, 1, 3, "x")).error == Error::malformed);
    assert(list(frame(6, 1, 3)).state == State::applied);
    assert(send(t, app, frame(1, 1, 1)).state == State::receiving && !t.reply());
    assert(list(frame(6, 2, 3)).error == Error::busy);
    auto end_session = [&](const auto &request) {
        return t.frame(request.data(), request.size(), 0, apply, &app, nullptr, nullptr,
                       [] { return true; });
    };
    assert(end_session(frame(7, 2, 0)).error == Error::busy);
    assert(send(t, app, frame(4, 1, 0)).error == Error::cancelled);
    assert(end_session(frame(7, 2, 1)).error == Error::malformed);
    assert(end_session(frame(7, 2, 0, "x")).error == Error::malformed);
    const auto ended = end_session(frame(7, 2, 0));
    assert(ended.state == State::applied && ended.id == 2 && !ended.received);
    uint8_t clock[] = {1, 5, 42, 0, 0, 0, 0x9f, 5, 59};
    auto sync = [&] {
        return t.frame(clock, sizeof(clock), 0, apply, &app,
                       [](uint32_t seconds) { return seconds == 86399; });
    };
    const auto synced = sync();
    assert(synced.id == 42 && synced.state == State::applied && !synced.received);
    clock[8] = 60;
    assert(sync().state == State::rejected);
    clock[8] = 59;
    clock[6] = 0xa0;
    assert(sync().state == State::rejected);
    auto s = upload(t, app, 0x12345678, empty);
    assert(s.state == State::applied && s.id == 0x12345678 && s.received == empty.size());
    const auto bytes = s.bytes();
    assert(bytes[0] == 1 && bytes[1] == 2 && bytes[2] == 0x78 && bytes[5] == 0x12 &&
           bytes[6] == 0 && bytes[10] == 0 && bytes[11] == 0);
    assert(app.called == 1 && app.displayed == empty);
    app.fail = true;
    s = upload(t, app, 2, empty);
    assert(s.error == Error::render && app.displayed == empty);
    app.fail = false;
    s = upload(t, app, 3, "{}");
    assert(s.error == Error::schema && app.displayed == empty);
    assert(send(t, app, frame(1, 0, 10)).error == Error::malformed);
    assert(send(t, app, frame(1, 4, 0)).error == Error::limit);
    assert(send(t, app, frame(1, 4, 8193)).error == Error::limit);
    assert(send(t, app, frame(1, 4, 8192)).state == State::receiving);
    assert(send(t, app, frame(1, 5, 10)).error == Error::busy);
    assert(send(t, app, frame(1, 4, 10, "x")).error == Error::malformed);
    assert(send(t, app, frame(2, 5, 0, "x")).error == Error::order);
    assert(send(t, app, frame(2, 4, 0, "x")).received == 1);
    assert(send(t, app, frame(2, 4, 0, "x")).error == Error::order);
    assert(send(t, app, frame(3, 4, 0)).error == Error::order);
    assert(send(t, app, frame(1, 6, 1)).state == State::receiving);
    assert(send(t, app, frame(2, 6, 0, "xx")).error == Error::limit);
    send(t, app, frame(1, 7, 10));
    assert(send(t, app, frame(2, 7, 0)).error == Error::malformed);
    send(t, app, frame(1, 8, 10));
    assert(send(t, app, frame(3, 8, 0)).error == Error::order);
    send(t, app, frame(1, 9, 10), 100);
    send(t, app, frame(2, 9, 0, "a"), 200);
    assert(!t.expire(10199)); assert(t.expire(10200));
    assert(t.status().error == Error::timeout && t.status().received == 1);
    assert(!t.expire(20000));
    send(t, app, frame(1, 10, 10));
    t.disconnect();
    assert(t.status().error == Error::cancelled);
    assert(send(t, app, frame(2, 10, 0, "a")).error == Error::order);
    send(t, app, frame(1, 11, 10));
    assert(send(t, app, frame(4, 11, 0)).error == Error::cancelled);
    send(t, app, frame(1, 12, 10));
    assert(send(t, app, frame(4, 12, 1)).error == Error::malformed);
    send(t, app, frame(1, 13, 10));
    auto bad = frame(2, 13, 0, "a"); bad[0] = 2;
    assert(send(t, app, bad).error == Error::malformed);
    assert(send(t, app, frame(2, 13, 0, "a")).error == Error::order);
    assert(send(t, app, {1, 2}).error == Error::malformed);
    assert(send(t, app, frame(99, 14, 0)).error == Error::malformed);
    assert(send(t, app, frame(2, 14, 0, std::string(13, 'a'))).error == Error::malformed);
    std::string maximum = empty + std::string(max_document - empty.size(), ' ');
    assert(upload(t, app, 15, maximum).state == State::applied);
}
void typography_motion_tests() {
    const std::string text = R"({"type":"text","x":0,"y":0,"width":480,"height":52,"text":"Large","color":"#ffffff","font_size":48,"align":"center"})";
    Document d;
    const auto json = screen(text);
    assert(parse_document(json.data(), json.size(), d));
    assert(d.widgets[0].font_size == 48 && d.widgets[0].align == Align::center);
    for (unsigned size : {12,16,20,24,32,40,48})
        assert(valid(screen(replace(text, "\"font_size\":48", "\"font_size\":" + std::to_string(size)))));
    assert(!valid(screen(replace(text, "\"font_size\":48", "\"font_size\":18"))));
    assert(!valid(screen(replace(text, "\"height\":52", "\"height\":51"))));
    for (unsigned size : {12,20,24,32,40,48}) {
        auto sized = replace(text, "\"font_size\":48", "\"font_size\":" + std::to_string(size));
        assert(valid(screen(replace(sized, "\"height\":52", "\"height\":" + std::to_string(font_line_height(size))))));
        assert(!valid(screen(replace(sized, "\"height\":52", "\"height\":" + std::to_string(font_line_height(size) - 1)))));
    }
    assert(!valid(screen(replace(text, "\"align\":\"center\"", "\"align\":\"middle\""))));
    assert(!valid(screen(replace(text, "\"font_size\":48", "\"font_size\":null"))));
    assert(!valid(screen(replace(text, "\"font_size\":48", "\"font_size\":48,\"font_size\":48"))));
    const std::string rect = R"({"type":"rect","x":0,"y":0,"width":12,"height":40,"color":"#ffffff","radius":4,"motion":{"preset":"pulse","duration_ms":1400,"repeat":3}})";
    assert(valid(screen(rect)));
    assert(valid(screen(rect + "," + rect)));
    const auto continuous = replace(rect, "\"repeat\":3", "\"repeat\":\"until_replaced\"");
    assert(valid(screen(continuous)));
    const auto colored = replace(rect, "\"repeat\":3", R"("repeat":3,"color_end":"#FF0000")");
    assert(valid(screen(colored)));
    assert(!valid(screen(replace(colored, "\"#FF0000\"", "null"))));
    assert(!valid(screen(replace(colored, "#FF0000", "#123"))));
    assert(!valid(screen(replace(colored, "\"repeat\":3", R"("repeat":3,"color_end":"#123456")"))));
    assert(!valid(screen(replace(continuous, "\"width\":12", "\"width\":65"))));
    assert(!valid(screen(replace(continuous, "\"repeat\":\"until_replaced\"", "\"repeat\":\"forever\""))));
    assert(!valid(screen(rect + "," + rect + "," + rect)));
    for (const auto &bad : {
        replace(rect, "\"radius\":4", "\"radius\":33"),
        replace(rect, "\"radius\":4", "\"radius\":4,\"radius\":4"),
        replace(rect, "\"width\":12", "\"width\":129"),
        replace(rect, "\"height\":40", "\"height\":129"),
        replace(rect, "\"duration_ms\":1400", "\"duration_ms\":999"),
        replace(rect, "\"duration_ms\":1400", "\"duration_ms\":2001"),
        replace(rect, "\"repeat\":3", "\"repeat\":-1"),
        replace(rect, "\"repeat\":3", "\"repeat\":0"),
        replace(rect, "\"repeat\":3", "\"repeat\":4"),
        replace(rect, "\"repeat\":3", "\"repeat\":3,\"repeat\":3"),
        replace(rect, "\"pulse\"", "\"blink\""),
        replace(rect, "\"repeat\":3", "\"repeat\":3,\"extra\":1"),
        replace(rect, "{\"preset\":\"pulse\",\"duration_ms\":1400,\"repeat\":3}", "null")
    }) assert(!valid(screen(bad)));
    assert(!valid(screen(replace(text, "\"align\":\"center\"", "\"motion\":{\"preset\":\"pulse\",\"duration_ms\":1400,\"repeat\":3}"))));
    Widget w;
    assert(motion_fade(w, 500) == 0);
    w.duration_ms = 1400; w.repeat = 3;
    assert(motion_fade(w, 0) == 0 && motion_fade(w, 350) == 15);
    assert(motion_fade(w, 700) == 30 && motion_fade(w, 1050) == 15);
    assert(motion_fade(w, 1400) == 0 && motion_fade(w, 3500) == 30);
    assert(motion_fade(w, 4200) == 0 && motion_fade(w, UINT32_MAX) == 0);
    w.repeat = 0;
    assert(motion_fade(w, 4200 + 700) == 30);
    assert(motion_fade(w, 1400 * 100 + 350) == 15);
}
int main(int argc, char **argv) {
    PairingKey key;
    for (unsigned t = 0; t < 4000; t += 100) assert(!key.sample(true, t));
    assert(!key.sample(false, 4000));
    assert(!key.sample(true, 4100) && !key.sample(false, 4200));
    for (unsigned t = 4300; t < 7300; t += 100) assert(!key.sample(true, t));
    assert(key.sample(true, 7300));
    for (unsigned t = 7400; t < 11000; t += 100) assert(!key.sample(true, t));
    assert(!key.sample(false, 11000));
    assert(!key.sample(true, 11100) && !key.sample(true, 15100));
    schema_tests(); transfer_tests(); typography_motion_tests();
    assert(argc == 2);
    std::ifstream input(argv[1]);
    assert(input.good());
    const std::string fixture{std::istreambuf_iterator<char>(input), {}};
    assert(valid(fixture));
    std::cout << "Schema, transfer lifecycle, allocation failure, 8192-byte upload, and shared dashboard passed\n";
}
