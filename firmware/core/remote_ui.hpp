#pragma once
#include <array>
#include <cstddef>
#include <cstdint>
#include <optional>

namespace remote_ui {
constexpr size_t max_document = 8192;
constexpr unsigned app_slots = 4;
enum class Lifetime : uint8_t { none, persistent, timed, activity };
struct App {
    char id[13]{};
    Lifetime lifetime{};
    uint32_t seconds{};
    bool removal() const { return id[0] && lifetime == Lifetime::none; }
};
using AppReply = std::array<uint8_t, 20>;
enum class Error : uint16_t {
    ok, malformed, busy, order, limit, schema, render, timeout, unauthorized, cancelled
};
enum class State : uint8_t { idle, receiving, applied, rejected };
struct Status {
    State state = State::idle;
    uint32_t id = 0;
    Error error = Error::ok;
    uint16_t received = 0;
    std::array<uint8_t, 12> bytes() const;
};
enum class Kind { text, rect, progress };
enum class Align { left, center, right };
struct Widget {
    Kind kind{};
    uint16_t x{}, y{}, width{}, height{}, value{};
    uint16_t font_size{16}, radius{}, duration_ms{}, repeat{};
    Align align{};
    uint32_t color{}, track{};
    std::optional<uint32_t> color_end;
    char text[129]{};
};
struct Document {
    App app{};
    uint32_t background{};
    std::optional<uint32_t> background_end;
    size_t count{};
    std::array<Widget, 24> widgets{};
};
static_assert(sizeof(Document) <= 4608, "Keep fixed screen models bounded");
constexpr uint16_t font_line_height(uint16_t size) {
    switch (size) {
        case 12: return 15;
        case 16: return 18;
        case 20: return 22;
        case 24: return 27;
        case 32: return 35;
        case 40: return 44;
        case 48: return 52;
        default: return 0;
    }
}
// Triangular pulse: repeat=0 continues until screen replacement.
inline unsigned motion_fade(const Widget &w, uint32_t elapsed_ms) {
    if (!w.duration_ms || (w.repeat && elapsed_ms >= uint32_t(w.duration_ms) * w.repeat)) return 0;
    const unsigned phase = elapsed_ms % w.duration_ms;
    return 60 * (phase <= w.duration_ms / 2 ? phase : w.duration_ms - phase) / w.duration_ms;
}
bool parse_document(const char *json, size_t length, Document &output);
using Apply = Error (*)(const char *, size_t, void *);
class Transfer {
public:
    Status frame(const uint8_t *data, size_t length, uint64_t now_ms,
                 Apply apply, void *context, bool (*sync_clock)(uint32_t) = nullptr,
                 bool (*list)(unsigned, AppReply &) = nullptr, bool (*end_session)() = nullptr);
    const std::optional<AppReply> &reply() const { return reply_; }
    bool expire(uint64_t now_ms);
    void disconnect();
    const Status &status() const { return status_; }
private:
    Status reject(uint32_t id, Error error, bool discard);
    std::array<char, max_document + 1> buffer_{};
    Status status_{};
    std::optional<AppReply> reply_;
    uint32_t active_id_{};
    uint16_t expected_{}, received_{};
    uint64_t last_ms_{};
};
}
