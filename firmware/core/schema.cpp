#include "remote_ui.hpp"
#include "cJSON.h"
#include <cmath>
#include <cstring>

namespace remote_ui {
// Reject permissive cJSON number syntax, embedded NUL, and deep input before allocation.
static bool lexical(const char *s, size_t n) {
    int depth = 0;
    bool string = false;
    for (size_t i = 0; i < n; ++i) {
        const unsigned char c = s[i];
        if (!c || c >= 128) return false;
        if (c < 32 && c != '\t' && c != '\n' && c != '\r') return false;
        if (string) {
            if (c < 32) return false;
            if (c == '"') string = false;
            else if (c == '\\') {
                if (++i == n) return false;
                if (s[i] == 'u') {
                    if (i + 4 >= n) return false;
                    unsigned value = 0;
                    for (int j = 0; j < 4; ++j) {
                        const char h = s[++i];
                        unsigned d;
                        if (h >= '0' && h <= '9') d = h - '0';
                        else if (h >= 'a' && h <= 'f') d = h - 'a' + 10;
                        else if (h >= 'A' && h <= 'F') d = h - 'A' + 10;
                        else return false;
                        value = value * 16 + d;
                    }
                    if (!value) return false;
                } else if (!std::strchr("\"\\/bfnrt", s[i])) return false;
            }
        } else if (c == '"') string = true;
        else if (c == '{' || c == '[') { if (++depth > 8) return false; }
        else if (c == '}' || c == ']') { if (--depth < 0) return false; }
        else if (c == '-') return false;
        else if (c >= '0' && c <= '9') {
            const bool zero = s[i] == '0';
            size_t digits = 1;
            while (i + 1 < n && s[i + 1] >= '0' && s[i + 1] <= '9') { ++i; ++digits; }
            if ((zero && digits > 1) || (i + 1 < n &&
                (s[i + 1] == '.' || s[i + 1] == 'e' || s[i + 1] == 'E'))) return false;
        }
    }
    return !string && depth == 0;
}
static bool fields(const cJSON *o, const char *const *names, size_t count, size_t required = 0) {
    if (!required) required = count;
    if (!cJSON_IsObject(o)) return false;
    for (size_t i = 0; i < required; ++i)
        if (!cJSON_GetObjectItemCaseSensitive(o, names[i])) return false;
    for (const cJSON *a = o->child; a; a = a->next) {
        bool known = false;
        for (size_t i = 0; i < count; ++i) if (!std::strcmp(a->string, names[i])) known = true;
        if (!known) return false;
        for (const cJSON *b = a->next; b; b = b->next)
            if (!std::strcmp(a->string, b->string)) return false;
    }
    return true;
}
static const cJSON *get(const cJSON *o, const char *key) {
    return cJSON_GetObjectItemCaseSensitive(o, key);
}
template<class T>
static bool integer(const cJSON *v, unsigned min, unsigned max, T &out) {
    if (!cJSON_IsNumber(v) || !std::isfinite(v->valuedouble) ||
        v->valuedouble < min || v->valuedouble > max ||
        std::floor(v->valuedouble) != v->valuedouble) return false;
    out = static_cast<T>(v->valuedouble);
    return true;
}
static bool app_id(const cJSON *value, App &app) {
    if (!cJSON_IsString(value)) return false;
    const char *id = value->valuestring;
    if (*id < 'a' || *id > 'z' || std::strlen(id) >= sizeof(app.id) ||
        id[std::strspn(id, "abcdefghijklmnopqrstuvwxyz0123456789_-")]) return false;
    std::strcpy(app.id, id);
    return true;
}
static bool app_fields(const cJSON *value, App &app) {
    const char *names[] = {"id", "lifetime", "seconds"};
    if (!fields(value, names, 3, 2) || !app_id(get(value, "id"), app)) return false;
    const auto *life = get(value, "lifetime");
    if (!cJSON_IsString(life)) return false;
    if (!std::strcmp(life->valuestring, "persistent")) app.lifetime = Lifetime::persistent;
    else if (!std::strcmp(life->valuestring, "activity")) app.lifetime = Lifetime::activity;
    else if (!std::strcmp(life->valuestring, "timed")) app.lifetime = Lifetime::timed;
    else return false;
    const auto *seconds = get(value, "seconds");
    return app.lifetime == Lifetime::timed ? integer(seconds, 1, 86400, app.seconds) : !seconds;
}
static bool repetition(const cJSON *v, uint16_t &out) {
    if (cJSON_IsString(v) && !std::strcmp(v->valuestring, "until_replaced")) {
        out = 0;
        return true;
    }
    return integer(v, 1, 3, out);
}
static bool color(const cJSON *v, uint32_t &out) {
    if (!cJSON_IsString(v) || std::strlen(v->valuestring) != 7 || v->valuestring[0] != '#') return false;
    out = 0;
    for (int i = 1; i < 7; ++i) {
        char c = v->valuestring[i];
        unsigned d;
        if (c >= '0' && c <= '9') d = c - '0';
        else if (c >= 'a' && c <= 'f') d = c - 'a' + 10;
        else if (c >= 'A' && c <= 'F') d = c - 'A' + 10;
        else return false;
        out = out * 16 + d;
    }
    return true;
}
bool parse_document(const char *json, size_t n, Document &output) {
    if (!n || n > max_document || !lexical(json, n)) return false;
    const char *end = nullptr;
    cJSON *root = cJSON_ParseWithLengthOpts(json, n, &end, false);
    if (!root) return false;
    while (end < json + n && (*end == ' ' || *end == '\t' || *end == '\r' || *end == '\n')) ++end;
    Document candidate{};
    const auto validate = [&]() {
        const char *top[] = {"version", "background", "widgets", "background_end", "app"};
        uint16_t version;
        if (end != json + n || !integer(get(root, "version"), 1, 1, version)) return false;
        if (const auto *remove = get(root, "remove")) {
            const char *keys[] = {"version", "remove"};
            return fields(root, keys, 2) && app_id(remove, candidate.app);
        }
        if (!fields(root, top, 5, 3) ||
            !color(get(root, "background"), candidate.background)) return false;
        if (const auto *app = get(root, "app"))
            if (!app_fields(app, candidate.app)) return false;
        if (const auto *bottom = get(root, "background_end"))
            if (!color(bottom, candidate.background_end.emplace())) return false;
        const cJSON *items = get(root, "widgets");
        if (!cJSON_IsArray(items) || cJSON_GetArraySize(items) > 24) return false;
        unsigned animated = 0;
        for (const cJSON *item = items->child; item; item = item->next) {
            Widget &w = candidate.widgets[candidate.count++];
            const cJSON *type = get(item, "type");
            if (!cJSON_IsString(type)) return false;
            const char *text_fields[] = {"type","x","y","width","height","text","color","font_size","align"};
            const char *rect_fields[] = {"type","x","y","width","height","color","radius","motion"};
            const char *progress_fields[] = {"type","x","y","width","height","value","color","track"};
            if (!std::strcmp(type->valuestring, "text")) {
                w.kind = Kind::text;
                if (!fields(item, text_fields, 9, 7)) return false;
                if (const auto *size = get(item, "font_size")) {
                    if (!integer(size, 12, 48, w.font_size)) return false;
                    switch (w.font_size) {
                        case 12: case 16: case 20: case 24: case 32: case 40: case 48: break;
                        default: return false;
                    }
                }
                if (const auto *align = get(item, "align")) {
                    if (!cJSON_IsString(align)) return false;
                    if (!std::strcmp(align->valuestring, "center")) w.align = Align::center;
                    else if (!std::strcmp(align->valuestring, "right")) w.align = Align::right;
                    else if (std::strcmp(align->valuestring, "left")) return false;
                }
                const cJSON *text = get(item, "text");
                if (!cJSON_IsString(text) || std::strlen(text->valuestring) > 128) return false;
                for (const unsigned char *p = reinterpret_cast<unsigned char *>(text->valuestring); *p; ++p)
                    if (*p < 32 || *p > 126) return false;
                std::strcpy(w.text, text->valuestring);
            } else if (!std::strcmp(type->valuestring, "rect")) {
                w.kind = Kind::rect;
                if (!fields(item, rect_fields, 8, 6)) return false;
                if (const auto *radius = get(item, "radius"))
                    if (!integer(radius, 0, 32, w.radius)) return false;
                if (const auto *motion = get(item, "motion")) {
                    const char *motion_fields[] = {"preset","duration_ms","repeat","color_end"};
                    const auto *preset = get(motion, "preset");
                    if (!fields(motion, motion_fields, 4, 3) || !cJSON_IsString(preset) ||
                        std::strcmp(preset->valuestring, "pulse") ||
                        !integer(get(motion, "duration_ms"), 1000, 2000, w.duration_ms) ||
                        !repetition(get(motion, "repeat"), w.repeat) || ++animated > 2) return false;
                    if (const auto *end_color = get(motion, "color_end"))
                        if (!color(end_color, w.color_end.emplace())) return false;
                }
            } else if (!std::strcmp(type->valuestring, "progress")) {
                w.kind = Kind::progress;
                if (!fields(item, progress_fields, 8) ||
                    !integer(get(item, "value"), 0, 100, w.value) ||
                    !color(get(item, "track"), w.track)) return false;
            } else return false;
            if (!integer(get(item, "x"), 0, 479, w.x) ||
                !integer(get(item, "y"), 0, 479, w.y) ||
                !integer(get(item, "width"), 1, 480, w.width) ||
                !integer(get(item, "height"), w.kind == Kind::text ?
                         (w.font_size == 16 ? 16 : font_line_height(w.font_size)) : 1, 480, w.height) ||
                w.x + w.width > 480 || w.y + w.height > 480 ||
                !color(get(item, "color"), w.color)) return false;
            if (w.duration_ms && (w.width > 128 || w.height > 128)) return false;
            if (w.duration_ms && !w.repeat && (w.width > 64 || w.height > 64)) return false;
        }
        return true;
    };
    const bool valid = validate();
    cJSON_Delete(root);
    if (valid) output = candidate;
    return valid;
}
}
