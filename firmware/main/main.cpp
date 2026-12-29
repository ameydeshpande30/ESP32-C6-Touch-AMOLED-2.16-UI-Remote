#include "display.hpp"
#include "pairing_key.hpp"
#include "driver/gpio.h"
#include "remote_ui.hpp"
#include "esp_log.h"
#include "esp_heap_caps.h"
#include "esp_random.h"
#include "esp_timer.h"
#include "freertos/FreeRTOS.h"
#include "freertos/queue.h"
#include "freertos/task.h"
#include "nvs.h"
#include "nvs_flash.h"
#include "nimble/nimble_port.h"
#include "nimble/nimble_port_freertos.h"
#include "host/ble_hs.h"
#include "host/ble_store.h"
#include "host/util/util.h"
#include "services/gap/ble_svc_gap.h"
#include "services/gatt/ble_svc_gatt.h"
#include <atomic>
#include <cstdio>
#include <cstdlib>
#include <cstring>

extern "C" void ble_store_config_init(void);

namespace {
constexpr const char *tag = "remote-ui";
constexpr uint16_t no_connection = BLE_HS_CONN_HANDLE_NONE;
const ble_uuid128_t service_uuid = BLE_UUID128_INIT(
    0x9e,0xca,0xdc,0x24,0x0e,0xe5,0xa9,0xe0,0x93,0xf3,0xa3,0xb5,0x01,0x00,0x40,0x6e);
const ble_uuid128_t rx_uuid = BLE_UUID128_INIT(
    0x9e,0xca,0xdc,0x24,0x0e,0xe5,0xa9,0xe0,0x93,0xf3,0xa3,0xb5,0x02,0x00,0x40,0x6e);
const ble_uuid128_t status_uuid = BLE_UUID128_INIT(
    0x9e,0xca,0xdc,0x24,0x0e,0xe5,0xa9,0xe0,0x93,0xf3,0xa3,0xb5,0x03,0x00,0x40,0x6e);
enum class WorkKind : uint8_t { frame, passkey };
struct Work {
    uint32_t epoch{};
    WorkKind kind{};
    uint8_t length{};
    uint8_t bytes[20]{};
    uint32_t passkey{};
};
StaticQueue_t queue_control;
uint8_t queue_storage[8 * sizeof(Work)];
QueueHandle_t queue;
remote_ui::Transfer transfer;
remote_ui::Document document;
std::atomic<uint32_t> epoch{1};
std::atomic<uint16_t> connection{no_connection};
std::atomic<bool> secure{false}, hide_pairing{false};
portMUX_TYPE worker_lock = portMUX_INITIALIZER_UNLOCKED;
bool processing;
std::atomic<bool> clear_pending{false};
std::atomic<bool> setup_pending{false};
std::atomic<bool> capture_pending{false};
std::atomic<bool> probe_pending{false};
uint16_t status_handle;
uint8_t address_type;
nvs_handle_t owner_nvs;
nvs_handle_t app_nvs;
bool storage_ready;
ble_addr_t owner{};
bool has_owner;
bool policy_valid;
portMUX_TYPE status_lock = portMUX_INITIALIZER_UNLOCKED;
std::array<uint8_t, 12> latest = remote_ui::Status{}.bytes();
std::optional<remote_ui::AppReply> app_reply;
uint32_t reply_epoch;
ble_npl_event clear_event;

uint64_t now_ms() { return esp_timer_get_time() / 1000; }
bool same_address(const ble_addr_t &a, const ble_addr_t &b) {
    return a.type == b.type && std::memcmp(a.val, b.val, sizeof(a.val)) == 0;
}
void terminate(uint16_t handle) {
    if (handle == no_connection) return;
    const int rc = ble_gap_terminate(handle, BLE_ERR_REM_USER_CONN_TERM);
    if (rc && rc != BLE_HS_ENOTCONN) ESP_LOGW(tag, "Disconnect request failed: %d", rc);
}
bool owner_connection(uint16_t handle) {
    ble_gap_conn_desc desc{};
    return policy_valid && has_owner && !ble_gap_conn_find(handle, &desc) &&
        same_address(owner, desc.peer_id_addr) && desc.sec_state.encrypted &&
        desc.sec_state.authenticated && desc.sec_state.bonded && desc.sec_state.key_size == 16;
}
void publish(const remote_ui::Status &status, uint32_t expected_epoch) {
    if (expected_epoch != epoch.load()) return;
    const auto bytes = status.bytes();
    portENTER_CRITICAL(&status_lock);
    latest = bytes;
    app_reply.reset();
    reply_epoch = expected_epoch;
    portEXIT_CRITICAL(&status_lock);
    const uint16_t handle = connection.load();
    if (!secure.load() || handle == no_connection) return;
    os_mbuf *packet = ble_hs_mbuf_from_flat(bytes.data(), bytes.size());
    if (!packet) { ESP_LOGW(tag, "Status notification allocation failed; read status to recover"); return; }
    const int rc = ble_gatts_notify_custom(handle, status_handle, packet);
    if (rc) ESP_LOGW(tag, "Status notification not delivered (%d); latest remains readable", rc);
}
int access(uint16_t handle, uint16_t, ble_gatt_access_ctxt *ctx, void *arg) {
    if (!secure.load() || !owner_connection(handle)) return BLE_ATT_ERR_INSUFFICIENT_AUTHEN;
    if (arg) {
        if (ctx->op != BLE_GATT_ACCESS_OP_READ_CHR) return BLE_ATT_ERR_READ_NOT_PERMITTED;
        remote_ui::AppReply bytes{};
        size_t size = latest.size();
        portENTER_CRITICAL(&status_lock);
        if (reply_epoch != epoch.load()) {
            const auto idle = remote_ui::Status{}.bytes();
            std::copy(idle.begin(), idle.end(), bytes.begin());
        } else if (app_reply) {
            bytes = *app_reply;
            size = bytes.size();
        } else std::copy(latest.begin(), latest.end(), bytes.begin());
        portEXIT_CRITICAL(&status_lock);
        return os_mbuf_append(ctx->om, bytes.data(), size) ? BLE_ATT_ERR_INSUFFICIENT_RES : 0;
    }
    if (ctx->op != BLE_GATT_ACCESS_OP_WRITE_CHR) return BLE_ATT_ERR_WRITE_NOT_PERMITTED;
    const size_t length = OS_MBUF_PKTLEN(ctx->om);
    if (length < 8 || length > 20) return BLE_ATT_ERR_INVALID_ATTR_VALUE_LEN;
    Work work{};
    work.kind = WorkKind::frame; work.epoch = epoch.load(); work.length = length;
    if (os_mbuf_copydata(ctx->om, 0, length, work.bytes)) return BLE_ATT_ERR_UNLIKELY;
    return xQueueSend(queue, &work, 0) == pdTRUE ? 0 : BLE_ATT_ERR_INSUFFICIENT_RES;
}
ble_gatt_chr_def characteristics[3]{};
ble_gatt_svc_def services[2]{};
void configure_service() {
    characteristics[0].uuid = &rx_uuid.u;
    characteristics[0].access_cb = access;
    characteristics[0].flags = BLE_GATT_CHR_F_WRITE | BLE_GATT_CHR_F_WRITE_ENC | BLE_GATT_CHR_F_WRITE_AUTHEN;
    characteristics[0].min_key_size = 16;
    characteristics[1].uuid = &status_uuid.u;
    characteristics[1].access_cb = access;
    characteristics[1].arg = reinterpret_cast<void *>(1);
    characteristics[1].flags = BLE_GATT_CHR_F_READ | BLE_GATT_CHR_F_NOTIFY |
        BLE_GATT_CHR_F_READ_ENC | BLE_GATT_CHR_F_READ_AUTHEN |
        BLE_GATT_CHR_F_NOTIFY_INDICATE_ENC | BLE_GATT_CHR_F_NOTIFY_INDICATE_AUTHEN;
    characteristics[1].min_key_size = 16;
    characteristics[1].val_handle = &status_handle;
    services[0].type = BLE_GATT_SVC_TYPE_PRIMARY;
    services[0].uuid = &service_uuid.u;
    services[0].characteristics = characteristics;
}
int gap(ble_gap_event *, void *);
void advertise() {
    if (!policy_valid || clear_pending.load()) return;
    ble_hs_adv_fields fields{};
    fields.flags = BLE_HS_ADV_F_DISC_GEN | BLE_HS_ADV_F_BREDR_UNSUP;
    fields.uuids128 = &service_uuid;
    fields.num_uuids128 = 1; fields.uuids128_is_complete = 1;
    int rc = ble_gap_adv_set_fields(&fields);
    if (rc) { ESP_LOGE(tag, "Advertising service configuration failed: %d", rc); return; }
    ble_hs_adv_fields response{};
    const char *name = "C6-Remote-UI";
    response.name = reinterpret_cast<const uint8_t *>(name);
    response.name_len = std::strlen(name); response.name_is_complete = 1;
    rc = ble_gap_adv_rsp_set_fields(&response);
    if (rc) { ESP_LOGE(tag, "Scan response configuration failed: %d", rc); return; }
    ble_gap_adv_params params{};
    params.conn_mode = BLE_GAP_CONN_MODE_UND;
    params.disc_mode = BLE_GAP_DISC_MODE_GEN;
    rc = ble_gap_adv_start(address_type, nullptr, BLE_HS_FOREVER, &params, gap, nullptr);
    if (rc) ESP_LOGE(tag, "Advertising failed: %d", rc);
}
bool save_owner(const ble_addr_t &address) {
    if (nvs_set_blob(owner_nvs, "owner", &address, sizeof(address)) != ESP_OK ||
        nvs_commit(owner_nvs) != ESP_OK) {
        ESP_LOGE(tag, "Cannot persist owner; refusing access (no bond erasure)");
        policy_valid = false;
        return false;
    }
    owner = address; has_owner = true;
    return true;
}
int gap(ble_gap_event *event, void *) {
    switch (event->type) {
    case BLE_GAP_EVENT_CONNECT: {
        if (event->connect.status) { advertise(); return 0; }
        const uint16_t handle = event->connect.conn_handle;
        if (!policy_valid || clear_pending.load()) {
            terminate(handle); return 0;
        }
        ble_gap_conn_desc desc{};
        if (ble_gap_conn_find(handle, &desc) || (has_owner && !same_address(owner, desc.peer_id_addr))) {
            terminate(handle); return 0;
        }
        portENTER_CRITICAL(&worker_lock);
        const bool accept = !processing && connection.load() == no_connection;
        if (accept) {
            secure = false; connection = handle; epoch.fetch_add(1);
        }
        portEXIT_CRITICAL(&worker_lock);
        if (!accept) { terminate(handle); return 0; }
        const int rc = ble_gap_security_initiate(handle);
        if (rc && rc != BLE_HS_EALREADY) { ESP_LOGW(tag, "Cannot initiate required security: %d", rc); terminate(handle); }
        return 0;
    }
    case BLE_GAP_EVENT_DISCONNECT:
        if (connection.load() == event->disconnect.conn.conn_handle) {
            secure = false; connection = no_connection; epoch.fetch_add(1); hide_pairing = true;
        }
        advertise();
        return 0;
    case BLE_GAP_EVENT_ENC_CHANGE: {
        const uint16_t handle = event->enc_change.conn_handle;
        ble_gap_conn_desc desc{};
        if (!policy_valid || event->enc_change.status || ble_gap_conn_find(handle, &desc) ||
            !desc.sec_state.encrypted || !desc.sec_state.authenticated || !desc.sec_state.bonded ||
            desc.sec_state.key_size != 16 ||
            (has_owner && !same_address(owner, desc.peer_id_addr))) {
            terminate(handle); return 0;
        }
        if (!has_owner && !save_owner(desc.peer_id_addr)) { terminate(handle); return 0; }
        secure = true; hide_pairing = true;
        return 0;
    }
    case BLE_GAP_EVENT_REPEAT_PAIRING:
        ESP_LOGW(tag, "Repeat pairing denied; use deliberate serial clear-bonds to replace owner");
        return BLE_GAP_REPEAT_PAIRING_IGNORE;
    case BLE_GAP_EVENT_PASSKEY_ACTION: {
        if (has_owner || event->passkey.params.action != BLE_SM_IOACT_DISP) {
            terminate(event->passkey.conn_handle); return 0;
        }
        Work work{};
        work.kind = WorkKind::passkey; work.epoch = epoch.load();
        work.passkey = esp_random() % 1000000;
        if (xQueueSend(queue, &work, 0) != pdTRUE) terminate(event->passkey.conn_handle);
        return 0;
    }
    case BLE_GAP_EVENT_ADV_COMPLETE:
        advertise(); return 0;
    default:
        return 0;
    }
}
void on_sync() {
    if (ble_hs_util_ensure_addr(0) || ble_hs_id_infer_auto(1, &address_type)) {
        ESP_LOGE(tag, "Private address initialization failed; not advertising"); return;
    }
    ble_addr_t bonded[1]{};
    int count = 0;
    if (ble_store_util_bonded_peers(bonded, &count, 1)) {
        policy_valid = false;
        ESP_LOGE(tag, "Cannot read bond store; not advertising"); return;
    }
    if (count && !has_owner && !save_owner(bonded[0])) return;
    if (has_owner && (!count || !same_address(owner, bonded[0]))) {
        policy_valid = false;
        ESP_LOGE(tag, "Owner and bond store disagree; use clear-bonds, not automatic recovery"); return;
    }
    advertise();
}
void on_reset(int reason) {
    secure = false; connection = no_connection; epoch.fetch_add(1); hide_pairing = true;
    ESP_LOGE(tag, "BLE host reset: %d", reason);
}
// Never use ble_store_util_status_rr: its overflow policy evicts an existing owner.
int store_status(ble_store_status_event *, void *) {
    policy_valid = false; secure = false;
    ESP_LOGE(tag, "Bond store failure; existing bonds retained");
    return BLE_HS_ESTORE_CAP;
}
void clear_bonds(ble_npl_event *) {
    ble_gap_adv_stop();
    secure = false;
    terminate(connection.load());
    epoch.fetch_add(1); hide_pairing = true;
    const int rc = ble_store_clear();
    esp_err_t erased = ESP_FAIL;
    if (!rc) {
        erased = nvs_erase_key(owner_nvs, "owner");
        if (erased == ESP_ERR_NVS_NOT_FOUND) erased = ESP_OK;
        if (erased == ESP_OK) erased = nvs_commit(owner_nvs);
    }
    if (rc || erased != ESP_OK) {
        policy_valid = false;
        ESP_LOGE(tag, "Explicit bond clearing failed: BLE=%d NVS=%s", rc, esp_err_to_name(erased));
    } else {
        owner = {}; has_owner = false; policy_valid = true;
        setup_pending = true;
        ESP_LOGI(tag, "Bonds cleared; first owner pairing enabled");
    }
    clear_pending = false;
    if (connection.load() == no_connection) advertise();
}
void request_pairing() {
    if (!clear_pending.exchange(true))
        ble_npl_eventq_put(nimble_port_get_dflt_eventq(), &clear_event);
}

constexpr const char *app_keys[] = {"slot0", "slot1", "slot2", "slot3"};
static_assert(std::size(app_keys) == remote_ui::app_slots);
remote_ui::Error save_app(unsigned slot, const char *json, size_t length) {
    using remote_ui::Error;
    if (!storage_ready) return Error::render;
    esp_err_t rc;
    if (json) {
        nvs_stats_t stats{};
        if (nvs_get_stats(nullptr, &stats) != ESP_OK) return Error::render;
        // available_entries already excludes NVS GC. Keep another page for the owner/bonds
        // and allow for the blob index and split-page chunk headers before replacing anything.
        if (stats.available_entries < 126 + 8 + (length + 31) / 32) return Error::limit;
        rc = nvs_set_blob(app_nvs, app_keys[slot], json, length);
    } else {
        rc = nvs_erase_key(app_nvs, app_keys[slot]);
        if (rc == ESP_ERR_NVS_NOT_FOUND) rc = ESP_OK;
    }
    if (rc == ESP_ERR_NVS_NOT_ENOUGH_SPACE) return Error::limit;
    if (rc == ESP_OK) rc = nvs_commit(app_nvs);
    if (rc != ESP_OK) ESP_LOGE(tag, "App storage failed: %s", esp_err_to_name(rc));
    return rc == ESP_OK ? Error::ok : Error::render;
}
void restore_apps() {
    if (nvs_open("ui-apps", NVS_READWRITE, &app_nvs) != ESP_OK) {
        ESP_LOGE(tag, "App store unavailable; persistence disabled");
        return;
    }
    storage_ready = true;
    for (unsigned i = 0; i < remote_ui::app_slots; ++i) {
        size_t size = 0;
        const auto rc = nvs_get_blob(app_nvs, app_keys[i], nullptr, &size);
        if (rc == ESP_ERR_NVS_NOT_FOUND) continue;
        char *json = rc == ESP_OK && size && size <= remote_ui::max_document ?
            static_cast<char *>(std::malloc(size)) : nullptr;
        if (!json || nvs_get_blob(app_nvs, app_keys[i], json, &size) != ESP_OK ||
            !remote_ui::parse_document(json, size, document) ||
            document.app.lifetime != remote_ui::Lifetime::persistent ||
            display_update(document, json, size, nullptr, i) != remote_ui::Error::ok) {
            ESP_LOGE(tag, "Cannot restore slot %u; retaining app store read-only", i);
            storage_ready = false;
        }
        std::free(json);
    }
}
remote_ui::Error apply(const char *json, size_t length, void *context) {
    const uint32_t expected_epoch = *static_cast<const uint32_t *>(context);
    if (!remote_ui::parse_document(json, length, document)) return remote_ui::Error::schema;
    if (epoch.load() != expected_epoch || !secure.load()) return remote_ui::Error::cancelled;
    const auto result = display_update(document, json, length, storage_ready ? save_app : nullptr);
    ESP_LOGI(tag, "Apply result=%u; free heap=%u, minimum=%u", static_cast<unsigned>(result),
             static_cast<unsigned>(heap_caps_get_free_size(MALLOC_CAP_8BIT)),
             static_cast<unsigned>(heap_caps_get_minimum_free_size(MALLOC_CAP_8BIT)));
    return result;
}
void worker(void *) {
    restore_apps();
    PairingKey key;
    constexpr auto key_pin = GPIO_NUM_10;
    gpio_config_t config{};
    config.pin_bit_mask = 1ULL << key_pin;
    config.mode = GPIO_MODE_INPUT;
    config.pull_up_en = GPIO_PULLUP_ENABLE;
    const auto key_rc = gpio_config(&config);
    if (key_rc != ESP_OK) ESP_LOGE(tag, "KEY pairing disabled: %s", esp_err_to_name(key_rc));
    uint32_t observed = epoch.load();
    while (true) {
        Work work{};
        const bool got = xQueueReceive(queue, &work, pdMS_TO_TICKS(100)) == pdTRUE;
        if (key_rc == ESP_OK && key.sample(gpio_get_level(key_pin) == 0, now_ms()))
            request_pairing();
        // Reserve the worker against GAP connection admission before running USB diagnostics.
        portENTER_CRITICAL(&worker_lock);
        processing = true;
        const bool disconnected = connection.load() == no_connection;
        portEXIT_CRITICAL(&worker_lock);
        const uint32_t current_epoch = epoch.load();
        if (current_epoch != observed) {
            transfer.disconnect(); observed = current_epoch;
            portENTER_CRITICAL(&status_lock);
            latest = remote_ui::Status{}.bytes();
            app_reply.reset();
            portEXIT_CRITICAL(&status_lock);
        }
        if (hide_pairing.exchange(false)) display_hide_passkey();
        if (setup_pending.exchange(false) && !display_end_session())
            ESP_LOGE(tag, "Could not show pairing setup");
        if (capture_pending.exchange(false) && (!disconnected || !display_capture()))
            ESP_LOGW(tag, "Screen capture refused or failed; disconnect BLE before capturing");
        if (probe_pending.exchange(false) && (!disconnected || !display_motion_probe()))
            ESP_LOGW(tag, "Motion probe refused or failed; disconnect BLE before probing");
        if (transfer.expire(now_ms())) publish(transfer.status(), current_epoch);
        if (got && work.epoch == current_epoch) {
            if (work.kind == WorkKind::passkey) {
                if (!display_passkey(work.passkey) || work.epoch != epoch.load()) terminate(connection.load());
                else {
                    ble_sm_io io{}; io.action = BLE_SM_IOACT_DISP; io.passkey = work.passkey;
                    const int rc = ble_sm_inject_io(connection.load(), &io);
                    if (rc) { ESP_LOGW(tag, "Passkey display injection failed: %d", rc); terminate(connection.load()); }
                }
            } else if (secure.load()) {
                const auto status = transfer.frame(work.bytes, work.length, now_ms(), apply, &work.epoch,
                                                   display_sync_clock, display_list, display_end_session);
                if (transfer.reply()) {
                    portENTER_CRITICAL(&status_lock);
                    app_reply = transfer.reply();
                    reply_epoch = current_epoch;
                    portEXIT_CRITICAL(&status_lock);
                } else publish(status, current_epoch);
            }
        }
        portENTER_CRITICAL(&worker_lock);
        processing = false;
        portEXIT_CRITICAL(&worker_lock);
    }
}
void serial_maintenance(void *) {
    char line[32]{};
    size_t size = 0;
    bool overflow = false;
    while (true) {
        const int c = std::getchar();
        if (c == EOF) { vTaskDelay(pdMS_TO_TICKS(100)); continue; }
        if (c == '\n' || c == '\r') {
            line[size] = '\0';
            if (!overflow && !std::strcmp(line, "clear-bonds"))
                request_pairing();
            else if (!overflow && (!std::strcmp(line, "capture") || !std::strcmp(line, "motion-probe"))) {
                if (connection.load() != no_connection) ESP_LOGW(tag, "Disconnect BLE before diagnostics");
                else if (!std::strcmp(line, "capture")) capture_pending = true;
                else probe_pending = true;
            } else if (size || overflow) ESP_LOGW(tag, "Maintenance command rejected; use clear-bonds, capture or motion-probe");
            size = 0; overflow = false;
        } else if (size + 1 < sizeof(line)) line[size++] = static_cast<char>(c);
        else overflow = true;
    }
}
void host(void *) { nimble_port_run(); nimble_port_freertos_deinit(); }
}

extern "C" void app_main() {
    // Never erase NVS automatically: initialization errors must not reopen pairing.
    esp_err_t rc = nvs_flash_init();
    if (rc != ESP_OK) { ESP_LOGE(tag, "NVS init failed, retained unchanged: %s", esp_err_to_name(rc)); return; }
    rc = nvs_open("remote-ui", NVS_READWRITE, &owner_nvs);
    if (rc != ESP_OK) { ESP_LOGE(tag, "Owner store open failed: %s", esp_err_to_name(rc)); return; }
    size_t size = sizeof(owner);
    rc = nvs_get_blob(owner_nvs, "owner", &owner, &size);
    if (rc != ESP_ERR_NVS_NOT_FOUND && (rc != ESP_OK || size != sizeof(owner))) {
        ESP_LOGE(tag, "Owner store invalid; no automatic reset"); return;
    }
    has_owner = rc == ESP_OK; policy_valid = true;
    if (!display_start()) { ESP_LOGE(tag, "Display startup failed; BLE disabled"); return; }
    queue = xQueueCreateStatic(8, sizeof(Work), queue_storage, &queue_control);
    if (!queue) { ESP_LOGE(tag, "Work queue allocation failed"); return; }
    rc = nimble_port_init();
    if (rc != ESP_OK) { ESP_LOGE(tag, "NimBLE init failed: %s", esp_err_to_name(rc)); return; }
    ble_svc_gap_init(); ble_svc_gatt_init();
    ble_hs_cfg.sync_cb = on_sync; ble_hs_cfg.reset_cb = on_reset;
    ble_hs_cfg.store_status_cb = store_status;
    ble_hs_cfg.sm_io_cap = BLE_HS_IO_DISPLAY_ONLY;
    ble_hs_cfg.sm_bonding = 1; ble_hs_cfg.sm_mitm = 1; ble_hs_cfg.sm_sc = 1;
    ble_hs_cfg.sm_our_key_dist = BLE_SM_PAIR_KEY_DIST_ENC | BLE_SM_PAIR_KEY_DIST_ID;
    ble_hs_cfg.sm_their_key_dist = BLE_SM_PAIR_KEY_DIST_ENC | BLE_SM_PAIR_KEY_DIST_ID;
    ble_store_config_init();
    configure_service();
    int result = ble_gatts_count_cfg(services);
    if (!result) result = ble_gatts_add_svcs(services);
    if (!result) result = ble_svc_gap_device_name_set("C6-Remote-UI");
    if (result) { ESP_LOGE(tag, "Secure GATT setup failed: %d", result); return; }
    ble_npl_event_init(&clear_event, clear_bonds, nullptr);
    if (xTaskCreate(worker, "ui-worker", 12288, nullptr, 4, nullptr) != pdPASS ||
        xTaskCreate(serial_maintenance, "maintenance", 3072, nullptr, 2, nullptr) != pdPASS) {
        ESP_LOGE(tag, "Task allocation failed; BLE host not started"); return;
    }
    nimble_port_freertos_init(host);
}
