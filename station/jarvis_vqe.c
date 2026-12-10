/*
 * jarvis_vqe — автономный процесс захвата ALSA и шумоподавления/AEC (VQE) для Станции
 * в режиме без штатной Алисы (no-alice).
 *
 * Динамически загружает /system/vendor/quasar/libs/libyandex_evil.so и libasound.so.2.
 * Захватывает многоканальный поток (4 микрофона + 2 loopback-канала на Lite 1),
 * прогоняет через YandexVqe и рассылает по Unix DGRAM сокетам:
 *   - очищенный канал vqe_0 (kind=6, idx=0, 16 кГц mono s16le) -> --mic-sock
 *   - сырой микрофон raw_mic (kind=1, idx=0, 16 кГц mono s16le) -> --raw-sock
 * Управляющий DGRAM-сокет (--ctl-sock):
 *   VOL <0..10>, ASR <0|1>, MUTE <0|1>, STATUS, LOOPBACK_TEST.
 */
#define _GNU_SOURCE
#include <ctype.h>
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <math.h>
#include <signal.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/prctl.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/un.h>
#include <time.h>
#include <unistd.h>

#define QUASAR_LIBS "/system/vendor/quasar/libs/"
#define DEFAULT_PRESET "auto"
#define DEFAULT_DEVICE "multi_capture"
#define DEFAULT_MODELS "/system/vendor/quasar/vqe_models"
#define DEFAULT_MIC_SOCK "/tmp/jarvisd/mic.sock"
#define DEFAULT_RAW_SOCK "/tmp/jarvisd/raw_mic.sock"
#define DEFAULT_CTL_SOCK "/tmp/jarvisd/vqe.ctl"
#define PRESET_OVERRIDE_FILE "/data/opt/jarvisd/vqe-preset"
#define QUASAR_CFG "/system/vendor/quasar/quasar.cfg"

/* Минимальные константы и объявления ALSA PCM (без зависимости от target-заголовков). */
typedef struct _snd_pcm snd_pcm_t;
typedef struct _snd_pcm_hw_params snd_pcm_hw_params_t;
typedef unsigned long snd_pcm_uframes_t;
typedef long snd_pcm_sframes_t;

enum {
    ALSA_STREAM_CAPTURE = 1,
    ALSA_ACCESS_RW_INTERLEAVED = 3,
    ALSA_FORMAT_S16_LE = 2,
    ALSA_FORMAT_S32_LE = 10
};

typedef struct {
    const char *key;
    const char *val;
} vqe_kv_t;

/* Функции libyandex_evil.so (ARMv7 hard-float C ABI). */
static void *(*vqe_cfg_preset)(const char *, void **);
static void *(*vqe_cfg_json_preset)(const char *, const char *, void **);
static void (*vqe_cfg_free)(void *);
static uint32_t (*vqe_cfg_mics)(void *);
static int32_t (*vqe_cfg_speakers)(void *);
static uint32_t (*vqe_cfg_in_rate)(void *);
static uint32_t (*vqe_cfg_out_rate)(void *);
static int32_t (*vqe_cfg_in_chunk)(void *);
static uint32_t (*vqe_cfg_proc_frame)(void *);

static void *(*vqe_create)(void *, const char *, size_t, const vqe_kv_t *, void **);
static void (*vqe_free)(void *);
static void *(*vqe_process)(void *, const float *, size_t, const float *, size_t);
static void *(*vqe_get_out)(void *, unsigned int, unsigned int, const float **, size_t *);
static void *(*vqe_get_doa)(void *, int32_t *);
static void *(*vqe_get_zone)(void *, uint32_t *);
static void *(*vqe_get_omni)(void *, uint32_t *);
static void *(*vqe_get_health)(void *, const float **, size_t *);
static void *(*vqe_get_shift)(void *, uint8_t[3], int32_t[3]);
static void *(*vqe_set_asr)(void *, uint8_t);
static void *(*vqe_set_vol)(void *, int32_t);
static void *(*vqe_is_degraded)(void *, uint8_t *);
static const char *(*vqe_err_msg)(void *);
static void (*vqe_err_free)(void *);

/* Опциональный анализатор loopback. */
static void *(*lb_create)(void **, const float *);
static void (*lb_free)(void *);
static void *(*lb_add)(void *, unsigned int, const float *, size_t);
static void *(*lb_process)(void *, void **);

/* Функции libasound.so.2. */
static int (*alsa_open)(snd_pcm_t **, const char *, int, int);
static int (*alsa_close)(snd_pcm_t *);
static int (*alsa_hw_malloc)(snd_pcm_hw_params_t **);
static void (*alsa_hw_free)(snd_pcm_hw_params_t *);
static int (*alsa_hw_any)(snd_pcm_t *, snd_pcm_hw_params_t *);
static int (*alsa_hw_set_access)(snd_pcm_t *, snd_pcm_hw_params_t *, int);
static int (*alsa_hw_set_format)(snd_pcm_t *, snd_pcm_hw_params_t *, int);
static int (*alsa_hw_set_rate_near)(snd_pcm_t *, snd_pcm_hw_params_t *, unsigned int *, int *);
static int (*alsa_hw_set_channels)(snd_pcm_t *, snd_pcm_hw_params_t *, unsigned int);
static int (*alsa_hw_set_period_near)(snd_pcm_t *, snd_pcm_hw_params_t *, snd_pcm_uframes_t *, int *);
static int (*alsa_hw_set_buf_near)(snd_pcm_t *, snd_pcm_hw_params_t *, snd_pcm_uframes_t *);
static int (*alsa_hw)(snd_pcm_t *, snd_pcm_hw_params_t *);
static int (*alsa_prepare)(snd_pcm_t *);
static snd_pcm_sframes_t (*alsa_readi)(snd_pcm_t *, void *, snd_pcm_uframes_t);
static int (*alsa_recover)(snd_pcm_t *, int, int);
static const char *(*alsa_strerror)(int);

static volatile sig_atomic_t g_running = 1;

static void on_signal(int sig) {
    (void)sig;
    g_running = 0;
}

static void log_vqe_err(const char *what, void *err) {
    if (!err) return;
    const char *m = vqe_err_msg ? vqe_err_msg(err) : NULL;
    fprintf(stderr, "jarvis-vqe: %s: %s\n", what, m ? m : "?");
    if (vqe_err_free) vqe_err_free(err);
}

#define LOAD_SYM(lib, var, name)                                        \
    do {                                                                \
        *(void **)&(var) = dlsym((lib), (name));                        \
        if (!(var)) {                                                   \
            fprintf(stderr, "jarvis-vqe: нет символа %s\n", (name));    \
            return -1;                                                  \
        }                                                               \
    } while (0)

static int load_vqe_libs(void) {
    const char *dir = getenv("JARVIS_QUASAR_LIBS");
    if (!dir || !*dir) dir = QUASAR_LIBS;
    char p[512];

    snprintf(p, sizeof(p), "%s/libiconv.so", dir);
    dlopen(p, RTLD_NOW | RTLD_GLOBAL);
    snprintf(p, sizeof(p), "%s/libtflite.so", dir);
    dlopen(p, RTLD_NOW | RTLD_GLOBAL);

    const char *evil_override = getenv("JARVIS_EVIL_LIB");
    if (evil_override && *evil_override) {
        snprintf(p, sizeof(p), "%s", evil_override);
    } else {
        snprintf(p, sizeof(p), "%s/libyandex_evil.so", dir);
    }
    void *lib = dlopen(p, RTLD_NOW | RTLD_GLOBAL);
    if (!lib) {
        fprintf(stderr, "jarvis-vqe: dlopen %s: %s\n", p, dlerror());
        return -1;
    }

    LOAD_SYM(lib, vqe_cfg_preset, "YandexVqeC_Config_CreateFromPreset");
    LOAD_SYM(lib, vqe_cfg_free, "YandexVqeC_Config_Free");
    LOAD_SYM(lib, vqe_cfg_mics, "YandexVqeC_Config_GetMicsCount");
    LOAD_SYM(lib, vqe_cfg_speakers, "YandexVqeC_Config_GetSpeakersCount");
    LOAD_SYM(lib, vqe_cfg_in_rate, "YandexVqeC_Config_GetInputSamplingRate");
    LOAD_SYM(lib, vqe_cfg_out_rate, "YandexVqeC_Config_GetOutputSamplingRate");
    LOAD_SYM(lib, vqe_cfg_in_chunk, "YandexVqeC_Config_GetInputChunkSize");
    LOAD_SYM(lib, vqe_cfg_proc_frame, "YandexVqeC_Config_GetProcessingFrame");
    LOAD_SYM(lib, vqe_create, "YandexVqeC_Create");
    LOAD_SYM(lib, vqe_free, "YandexVqeC_Free");
    LOAD_SYM(lib, vqe_process, "YandexVqeC_Process");
    LOAD_SYM(lib, vqe_get_out, "YandexVqeC_GetOutputChannelData");
    LOAD_SYM(lib, vqe_err_msg, "YandexVqeC_Error_GetMessage");
    LOAD_SYM(lib, vqe_err_free, "YandexVqeC_Error_Free");

    *(void **)&vqe_cfg_json_preset = dlsym(lib, "YandexVqeC_Config_CreateFromJsonPreset");
    *(void **)&vqe_get_doa = dlsym(lib, "YandexVqeC_GetDoa");
    *(void **)&vqe_get_zone = dlsym(lib, "YandexVqeC_GetCurrentActiveZone");
    *(void **)&vqe_get_omni = dlsym(lib, "YandexVqeC_GetOmniMicIndex");
    *(void **)&vqe_get_health = dlsym(lib, "YandexVqeC_GetMicHealthConfidences");
    *(void **)&vqe_get_shift = dlsym(lib, "YandexVqeC_GetMicSpeakShift");
    *(void **)&vqe_set_asr = dlsym(lib, "YandexVqeC_SetASRMode");
    *(void **)&vqe_set_vol = dlsym(lib, "YandexVqeC_SetSpeakerVolume");
    *(void **)&vqe_is_degraded = dlsym(lib, "YandexVqeC_IsDegradationModeEnabled");

    *(void **)&lb_create = dlsym(lib, "YandexVqeC_LoopbackSineAnalyzer_Create");
    *(void **)&lb_free = dlsym(lib, "YandexVqeC_LoopbackSineAnalyzer_Free");
    *(void **)&lb_add = dlsym(lib, "YandexVqeC_LoopbackSineAnalyzer_AddChannelData");
    *(void **)&lb_process = dlsym(lib, "YandexVqeC_LoopbackSineAnalyzer_Process");
    return 0;
}

static int load_alsa_lib(void) {
    void *lib = dlopen("libasound.so.2", RTLD_NOW | RTLD_LOCAL);
    if (!lib) lib = dlopen("libasound.so", RTLD_NOW | RTLD_LOCAL);
    if (!lib) {
        const char *dir = getenv("JARVIS_QUASAR_LIBS");
        if (!dir || !*dir) dir = QUASAR_LIBS;
        char p[512];
        snprintf(p, sizeof(p), "%s/libasound.so.2", dir);
        lib = dlopen(p, RTLD_NOW | RTLD_LOCAL);
    }
    if (!lib) {
        fprintf(stderr, "jarvis-vqe: dlopen libasound: %s\n", dlerror());
        return -1;
    }
    LOAD_SYM(lib, alsa_open, "snd_pcm_open");
    LOAD_SYM(lib, alsa_close, "snd_pcm_close");
    LOAD_SYM(lib, alsa_hw_malloc, "snd_pcm_hw_params_malloc");
    LOAD_SYM(lib, alsa_hw_free, "snd_pcm_hw_params_free");
    LOAD_SYM(lib, alsa_hw_any, "snd_pcm_hw_params_any");
    LOAD_SYM(lib, alsa_hw_set_access, "snd_pcm_hw_params_set_access");
    LOAD_SYM(lib, alsa_hw_set_format, "snd_pcm_hw_params_set_format");
    LOAD_SYM(lib, alsa_hw_set_rate_near, "snd_pcm_hw_params_set_rate_near");
    LOAD_SYM(lib, alsa_hw_set_channels, "snd_pcm_hw_params_set_channels");
    LOAD_SYM(lib, alsa_hw_set_period_near, "snd_pcm_hw_params_set_period_size_near");
    LOAD_SYM(lib, alsa_hw_set_buf_near, "snd_pcm_hw_params_set_buffer_size_near");
    LOAD_SYM(lib, alsa_hw, "snd_pcm_hw_params");
    LOAD_SYM(lib, alsa_prepare, "snd_pcm_prepare");
    LOAD_SYM(lib, alsa_readi, "snd_pcm_readi");
    LOAD_SYM(lib, alsa_recover, "snd_pcm_recover");
    LOAD_SYM(lib, alsa_strerror, "snd_strerror");
    return 0;
}

static int open_dgram_dest(const char *path, struct sockaddr_un *out, socklen_t *out_len) {
    if (!path || !*path || strlen(path) >= sizeof(out->sun_path)) return -1;
    memset(out, 0, sizeof(*out));
    out->sun_family = AF_UNIX;
    strcpy(out->sun_path, path);
    *out_len = (socklen_t)(offsetof(struct sockaddr_un, sun_path) + strlen(path) + 1);
    return socket(AF_UNIX, SOCK_DGRAM | SOCK_CLOEXEC | SOCK_NONBLOCK, 0);
}

static int open_ctl_socket(const char *path) {
    if (!path || !*path || strlen(path) >= sizeof(((struct sockaddr_un *)0)->sun_path)) return -1;
    unlink(path);
    int fd = socket(AF_UNIX, SOCK_DGRAM | SOCK_CLOEXEC | SOCK_NONBLOCK, 0);
    if (fd < 0) return -1;
    struct sockaddr_un addr;
    memset(&addr, 0, sizeof(addr));
    addr.sun_family = AF_UNIX;
    strcpy(addr.sun_path, path);
    socklen_t len = (socklen_t)(offsetof(struct sockaddr_un, sun_path) + strlen(path) + 1);
    if (bind(fd, (struct sockaddr *)&addr, len) != 0) {
        fprintf(stderr, "jarvis-vqe: bind %s: %s\n", path, strerror(errno));
        close(fd);
        return -1;
    }
    chmod(path, 0660);
    return fd;
}

static int16_t f32_to_s16(float x) {
    if (x != x) return 0;
    if (x >= 1.0f) return 32767;
    if (x <= -1.0f) return -32768;
    return (int16_t)(x * 32768.0f);
}

static int send_pcm_f32(int fd, const struct sockaddr_un *dst, socklen_t dlen,
                        const float *samples, size_t n, int muted) {
    if (fd < 0 || n == 0) return 0;
    int16_t pkt[160];
    int sent_any = 0;
    for (size_t off = 0; off < n;) {
        size_t c = n - off < 160 ? n - off : 160;
        if (muted) {
            memset(pkt, 0, c * sizeof(int16_t));
        } else {
            for (size_t i = 0; i < c; i++) pkt[i] = f32_to_s16(samples[off + i]);
        }
        if (sendto(fd, pkt, c * sizeof(int16_t), MSG_DONTWAIT | MSG_NOSIGNAL,
                   (const struct sockaddr *)dst, dlen) > 0) {
            sent_any = 1;
        }
        off += c;
    }
    return sent_any;
}

static int send_pcm_s16(int fd, const struct sockaddr_un *dst, socklen_t dlen,
                        const int16_t *samples, size_t n, int muted) {
    if (fd < 0 || n == 0) return 0;
    int16_t zeros[160];
    if (muted) memset(zeros, 0, sizeof(zeros));
    int sent_any = 0;
    for (size_t off = 0; off < n;) {
        size_t c = n - off < 160 ? n - off : 160;
        const int16_t *src = muted ? zeros : (samples + off);
        if (sendto(fd, src, c * sizeof(int16_t), MSG_DONTWAIT | MSG_NOSIGNAL,
                   (const struct sockaddr *)dst, dlen) > 0) {
            sent_any = 1;
        }
        off += c;
    }
    return sent_any;
}

typedef struct {
    void *vqe;
    const char *preset;
    int volume;
    int asr_mode;
    int muted;
    int fallback_raw;
    uint64_t frames;
    uint64_t xruns;
} vqe_state_t;

static void build_status_json(const vqe_state_t *st, char *buf, size_t sz, int loopback_mode) {
    int32_t doa = 0;
    int has_doa = 0;
    uint32_t zone = 0;
    int has_zone = 0;
    uint32_t omni = 0;
    int has_omni = 0;
    uint8_t degraded = 0;
    const float *health = NULL;
    size_t health_n = 0;
    uint8_t shift_valid[3] = {0, 0, 0};
    int32_t shifts[3] = {0, 0, 0};

    if (st->vqe) {
        if (vqe_get_doa) {
            void *e = vqe_get_doa(st->vqe, &doa);
            if (!e && doa >= 0 && doa <= 360) has_doa = 1;
            else if (e && vqe_err_free) vqe_err_free(e);
        }
        if (vqe_get_zone) {
            void *e = vqe_get_zone(st->vqe, &zone);
            if (!e) has_zone = 1;
            else if (vqe_err_free) vqe_err_free(e);
        }
        if (vqe_get_omni) {
            void *e = vqe_get_omni(st->vqe, &omni);
            if (!e) has_omni = 1;
            else if (vqe_err_free) vqe_err_free(e);
        }
        if (vqe_is_degraded) {
            void *e = vqe_is_degraded(st->vqe, &degraded);
            if (e && vqe_err_free) vqe_err_free(e);
        }
        if (vqe_get_health) {
            void *e = vqe_get_health(st->vqe, &health, &health_n);
            if (e) {
                if (vqe_err_free) vqe_err_free(e);
                health = NULL;
                health_n = 0;
            }
        }
        if (vqe_get_shift) {
            void *e = vqe_get_shift(st->vqe, shift_valid, shifts);
            if (e) {
                if (vqe_err_free) vqe_err_free(e);
                memset(shift_valid, 0, sizeof(shift_valid));
            }
        }
    }

    char health_s[128] = "[]";
    if (health && health_n > 0 && health_n <= 16) {
        size_t pos = (size_t)snprintf(health_s, sizeof(health_s), "[");
        for (size_t i = 0; i < health_n && pos + 16 < sizeof(health_s); i++) {
            pos += (size_t)snprintf(health_s + pos, sizeof(health_s) - pos, "%s%.3f", i ? "," : "", health[i]);
        }
        snprintf(health_s + pos, sizeof(health_s) - pos, "]");
    }

    char shift_s[24] = "null";
    for (int i = 0; i < 3; i++) {
        if (shift_valid[i]) {
            snprintf(shift_s, sizeof(shift_s), "%d", (int)shifts[i]);
            break;
        }
    }

    if (loopback_mode) {
        snprintf(buf, sz,
                 "{\"ok\":%s,\"mic_health\":%s,\"speak_shift_ms\":%s,\"degraded\":%s}",
                 st->vqe ? "true" : "false", health_s, shift_s, degraded ? "true" : "false");
    } else {
        char doa_s[24], zone_s[24], omni_s[24];
        if (has_doa) snprintf(doa_s, sizeof(doa_s), "%d", (int)doa);
        else snprintf(doa_s, sizeof(doa_s), "null");
        if (has_zone) snprintf(zone_s, sizeof(zone_s), "%u", (unsigned)zone);
        else snprintf(zone_s, sizeof(zone_s), "null");
        if (has_omni) snprintf(omni_s, sizeof(omni_s), "%u", (unsigned)omni);
        else snprintf(omni_s, sizeof(omni_s), "null");
        snprintf(buf, sz,
                 "{\"doa_deg\":%s,\"active_zone\":%s,\"omni_mic\":%s,\"mic_health\":%s,\"degraded\":%s,"
                 "\"speak_shift_ms\":%s,\"volume\":%d,\"asr_mode\":%s,"
                 "\"muted\":%s,\"fallback_raw\":%s,\"frames\":%llu,\"xruns\":%llu,\"preset\":\"%s\"}",
                 doa_s, zone_s, omni_s, health_s, degraded ? "true" : "false",
                 shift_s, st->volume, st->asr_mode ? "true" : "false",
                 st->muted ? "true" : "false", st->fallback_raw ? "true" : "false",
                 (unsigned long long)st->frames, (unsigned long long)st->xruns,
                 st->preset ? st->preset : "");
    }
}

static void poll_ctl(int ctl_fd, vqe_state_t *st) {
    if (ctl_fd < 0) return;
    char cmd[256];
    struct sockaddr_un peer;
    socklen_t plen;
    for (int iter = 0; iter < 16; iter++) {
        plen = sizeof(peer);
        ssize_t n = recvfrom(ctl_fd, cmd, sizeof(cmd) - 1, MSG_DONTWAIT,
                             (struct sockaddr *)&peer, &plen);
        if (n <= 0) break;
        cmd[n] = '\0';
        while (n > 0 && (cmd[n - 1] == '\n' || cmd[n - 1] == '\r' || cmd[n - 1] == ' '))
            cmd[--n] = '\0';

        char reply[512];
        reply[0] = '\0';
        if (strncmp(cmd, "VOL ", 4) == 0 || strstr(cmd, "\"volume\"") != NULL) {
            const char *vp = strncmp(cmd, "VOL ", 4) == 0 ? cmd + 4 : strstr(cmd, "\"level\":");
            if (vp && *vp == '"') vp += 8;
            while (vp && (*vp == ' ' || *vp == ':')) vp++;
            int v = vp ? atoi(vp) : st->volume;
            if (v < 0) v = 0;
            if (v > 10) v = 10;
            st->volume = v;
            if (st->vqe && vqe_set_vol) {
                void *e = vqe_set_vol(st->vqe, v);
                log_vqe_err("SetSpeakerVolume", e);
            }
            snprintf(reply, sizeof(reply), "{\"ok\":true}\n");
        } else if (strncmp(cmd, "ASR ", 4) == 0 || strstr(cmd, "\"asr\"") != NULL) {
            int active = strncmp(cmd, "ASR ", 4) == 0
                             ? (atoi(cmd + 4) != 0)
                             : (strstr(cmd, "true") != NULL || strstr(cmd, ":1") != NULL);
            st->asr_mode = active;
            if (st->vqe && vqe_set_asr) {
                void *e = vqe_set_asr(st->vqe, (uint8_t)active);
                log_vqe_err("SetASRMode", e);
            }
            snprintf(reply, sizeof(reply), "{\"ok\":true}\n");
        } else if (strncmp(cmd, "MUTE ", 5) == 0 || strstr(cmd, "\"mute\"") != NULL) {
            st->muted = strncmp(cmd, "MUTE ", 5) == 0
                            ? (atoi(cmd + 5) != 0)
                            : (strstr(cmd, "true") != NULL || strstr(cmd, ":1") != NULL);
            snprintf(reply, sizeof(reply), "{\"ok\":true}\n");
        } else if (strcmp(cmd, "STATUS") == 0 || strstr(cmd, "\"status\"") != NULL) {
            build_status_json(st, reply, sizeof(reply), 0);
        } else if (strcmp(cmd, "LOOPBACK_TEST") == 0 || strstr(cmd, "\"loopback") != NULL) {
            build_status_json(st, reply, sizeof(reply), 1);
        } else {
            snprintf(reply, sizeof(reply), "{\"ok\":false,\"error\":\"unknown command\"}\n");
        }
        if (reply[0] && plen > (socklen_t)offsetof(struct sockaddr_un, sun_path)) {
            (void)sendto(ctl_fd, reply, strlen(reply), MSG_DONTWAIT | MSG_NOSIGNAL,
                         (const struct sockaddr *)&peer, plen);
        }
    }
}

static size_t read_file_text(const char *path, char *buf, size_t sz) {
    if (!buf || sz == 0) return 0;
    buf[0] = '\0';
    int fd = open(path, O_RDONLY | O_CLOEXEC);
    if (fd < 0) return 0;
    size_t off = 0;
    while (off + 1 < sz) {
        ssize_t n = read(fd, buf + off, sz - 1 - off);
        if (n <= 0) break;
        off += (size_t)n;
    }
    close(fd);
    for (size_t i = 0; i < off; i++) {
        if (buf[i] == '\0') buf[i] = ' ';
    }
    buf[off] = '\0';
    return off;
}

static int extract_json_str(const char *json, const char *key, char *out, size_t out_sz) {
    if (!json || !key || !out || out_sz < 2) return 0;
    out[0] = '\0';
    char pat[64];
    snprintf(pat, sizeof(pat), "\"%s\"", key);
    size_t plen = strlen(pat);
    const char *p = json;
    while ((p = strstr(p, pat)) != NULL) {
        const char *cur = p + plen;
        while (*cur && isspace((unsigned char)*cur)) cur++;
        if (*cur != ':') {
            p += plen;
            continue;
        }
        cur++;
        while (*cur && isspace((unsigned char)*cur)) cur++;
        if (*cur != '"') {
            p += plen;
            continue;
        }
        cur++;
        const char *end = strchr(cur, '"');
        if (!end || end == cur) return 0;
        size_t len = (size_t)(end - cur);
        if (len >= out_sz) len = out_sz - 1;
        memcpy(out, cur, len);
        out[len] = '\0';
        return 1;
    }
    return 0;
}

static int str_contains_ci(const char *haystack, const char *needle) {
    if (!haystack || !needle || !*needle) return 0;
    size_t nlen = strlen(needle);
    for (const char *h = haystack; *h; h++) {
        size_t i = 0;
        while (i < nlen && h[i] &&
               tolower((unsigned char)h[i]) == tolower((unsigned char)needle[i])) {
            i++;
        }
        if (i == nlen) return 1;
    }
    return 0;
}

static void push_preset(char cands[16][64], int *count, const char *raw) {
    if (!raw || !*raw || *count >= 16) return;
    while (*raw && isspace((unsigned char)*raw)) raw++;
    size_t len = strlen(raw);
    while (len > 0 && isspace((unsigned char)raw[len - 1])) len--;
    if (len == 0 || len >= 64) return;
    char tmp[64];
    memcpy(tmp, raw, len);
    tmp[len] = '\0';
    if (strcmp(tmp, "auto") == 0) return;
    for (int i = 0; i < *count; i++) {
        if (strcmp(cands[i], tmp) == 0) return;
    }
    memcpy(cands[*count], tmp, len + 1);
    (*count)++;
}

static int collect_preset_candidates(const char *explicit_preset, char cands[16][64]) {
    int count = 0;
    if (explicit_preset && *explicit_preset && strcmp(explicit_preset, "auto") != 0) {
        push_preset(cands, &count, explicit_preset);
        return count;
    }

    push_preset(cands, &count, getenv("JARVIS_VQE_PRESET"));

    char ov[128];
    if (read_file_text(PRESET_OVERRIDE_FILE, ov, sizeof(ov)) > 0) {
        char *nl = strpbrk(ov, "\r\n");
        if (nl) *nl = '\0';
        push_preset(cands, &count, ov);
    }

    char *cfg = malloc(32768);
    if (cfg) {
        if (read_file_text(QUASAR_CFG, cfg, 32768) > 0) {
            const char *keys[4] = { "vqePreset", "vqe_preset", "vqeType", "deviceType" };
            char val[64];
            for (int i = 0; i < 4; i++) {
                if (extract_json_str(cfg, keys[i], val, sizeof(val))) {
                    push_preset(cands, &count, val);
                }
            }
        }
        free(cfg);
    }

    const char *dt_paths[3] = {
        "/proc/device-tree/compatible",
        "/proc/device-tree/amlogic-dt-id",
        "/proc/device-tree/model"
    };
    char dt[1024];
    size_t dt_pos = 0;
    dt[0] = '\0';
    for (int i = 0; i < 3 && dt_pos + 2 < sizeof(dt); i++) {
        size_t n = read_file_text(dt_paths[i], dt + dt_pos, sizeof(dt) - dt_pos - 1);
        if (n > 0) {
            dt_pos += n;
            dt[dt_pos++] = ' ';
            dt[dt_pos] = '\0';
        }
    }

    if (str_contains_ci(dt, "cucumber")) {
        push_preset(cands, &count, "cucumber");
        push_preset(cands, &count, "yandexstation_midi");
        push_preset(cands, &count, "yandexmidi");
    }
    if (str_contains_ci(dt, "pickle")) push_preset(cands, &count, "pickle");
    if (str_contains_ci(dt, "bergamot")) push_preset(cands, &count, "bergamot");
    if (str_contains_ci(dt, "orion")) push_preset(cands, &count, "orion");
    if (str_contains_ci(dt, "plum") || str_contains_ci(dt, "prune")) {
        push_preset(cands, &count, "plum");
        push_preset(cands, &count, "yandexmicro_2");
    }
    if (str_contains_ci(dt, "mango") || str_contains_ci(dt, "dmpv")) {
        push_preset(cands, &count, "mango");
    }
    if (str_contains_ci(dt, "station-mini2") || str_contains_ci(dt, "station-mini-2")) {
        push_preset(cands, &count, "yandexmini_2");
    }
    if (str_contains_ci(dt, "station-midi")) {
        push_preset(cands, &count, "yandexmidi");
        push_preset(cands, &count, "yandexstation_2");
    }
    if (str_contains_ci(dt, "station-micro")) push_preset(cands, &count, "yandexmicro");
    if (str_contains_ci(dt, "station-mini")) push_preset(cands, &count, "yandexmini");

    push_preset(cands, &count, "yandexmicro");
    return count;
}

static void *init_vqe(const char *preset, const char *models_dir,
                      uint32_t *out_mics, uint32_t *out_spks,
                      uint32_t *out_in_rate, uint32_t *out_out_rate,
                      uint32_t *out_chunk) {
    void *cfg = NULL;
    void *err = vqe_cfg_preset(preset, &cfg);
    if (err || !cfg) {
        log_vqe_err("Config_CreateFromPreset", err);
        return NULL;
    }
    uint32_t mics = vqe_cfg_mics(cfg);
    int32_t spks = vqe_cfg_speakers(cfg);
    uint32_t in_rate = vqe_cfg_in_rate(cfg);
    uint32_t out_rate = vqe_cfg_out_rate(cfg);
    int32_t chunk = vqe_cfg_in_chunk(cfg);
    if (mics == 0 || mics > 16 || spks < 0 || spks > 8 || chunk <= 0 || chunk > 16384) {
        fprintf(stderr, "jarvis-vqe: странная геометрия cfg: mics=%u spks=%d chunk=%d\n",
                mics, spks, chunk);
        vqe_cfg_free(cfg);
        return NULL;
    }

    const char *mdir = (models_dir && *models_dir) ? models_dir : "";
    char nr_nnet[512];
    snprintf(nr_nnet, sizeof(nr_nnet), "%s/noise_reducer/model_call.nnet", mdir);
    vqe_kv_t kv[1];
    size_t n_kv = 0;
    if (access(nr_nnet, R_OK) == 0) {
        kv[0].key = "noise_reducer";
        kv[0].val = nr_nnet;
        n_kv = 1;
    }

    void *vqe = NULL;
    err = vqe_create(cfg, mdir, n_kv, n_kv ? kv : NULL, &vqe);
    if ((err || !vqe) && n_kv > 0) {
        log_vqe_err("Create(kv)", err);
        char nr_dir[512];
        snprintf(nr_dir, sizeof(nr_dir), "%s/noise_reducer", mdir);
        kv[0].val = nr_dir;
        err = vqe_create(cfg, mdir, 1, kv, &vqe);
    }
    if ((err || !vqe) && n_kv > 0) {
        log_vqe_err("Create(kv-dir)", err);
        err = vqe_create(cfg, mdir, 0, NULL, &vqe);
    }
    vqe_cfg_free(cfg);
    if (err || !vqe) {
        log_vqe_err("YandexVqeC_Create", err);
        return NULL;
    }

    *out_mics = mics;
    *out_spks = (uint32_t)spks;
    *out_in_rate = in_rate;
    *out_out_rate = out_rate;
    *out_chunk = (uint32_t)chunk;
    return vqe;
}

static void copy_preset_name(char *dst, size_t dst_sz, const char *src) {
    if (!dst || dst_sz == 0) return;
    size_t n = 0;
    if (src) {
        while (src[n] != '\0' && n + 1 < dst_sz) {
            dst[n] = src[n];
            n++;
        }
    }
    dst[n] = '\0';
}

static void *init_vqe_auto(const char *explicit_preset, const char *models_dir,
                           char *chosen_preset, size_t chosen_sz,
                           uint32_t *out_mics, uint32_t *out_spks,
                           uint32_t *out_in_rate, uint32_t *out_out_rate,
                           uint32_t *out_chunk) {
    char cands[16][64];
    int count = collect_preset_candidates(explicit_preset, cands);
    if (count > 0) {
        copy_preset_name(chosen_preset, chosen_sz, cands[0]);
    } else if (chosen_sz > 0) {
        copy_preset_name(chosen_preset, chosen_sz,
                         (explicit_preset && *explicit_preset) ? explicit_preset : "yandexmicro");
    }
    for (int i = 0; i < count; i++) {
        void *vqe = init_vqe(cands[i], models_dir, out_mics, out_spks, out_in_rate, out_out_rate, out_chunk);
        if (vqe) {
            copy_preset_name(chosen_preset, chosen_sz, cands[i]);
            return vqe;
        }
    }
    return NULL;
}

/* Вспомогательный запуск ALSA capture с автоопределением S16_LE / S32_LE. */
static snd_pcm_t *open_alsa_capture(const char *dev, unsigned int *in_out_rate, unsigned int channels,
                                    snd_pcm_uframes_t period, int *out_fmt) {
    snd_pcm_t *pcm = NULL;
    int rc = alsa_open(&pcm, dev, ALSA_STREAM_CAPTURE, 0);
    if (rc < 0 || !pcm) {
        fprintf(stderr, "jarvis-vqe: alsa open %s: %s\n", dev, alsa_strerror(rc));
        return NULL;
    }
    snd_pcm_hw_params_t *hw = NULL;
    if (alsa_hw_malloc(&hw) < 0 || !hw) {
        alsa_close(pcm);
        return NULL;
    }
    const int fmts[2] = {ALSA_FORMAT_S16_LE, ALSA_FORMAT_S32_LE};
    int chosen = -1;
    unsigned int rate = in_out_rate && *in_out_rate ? *in_out_rate : 16000;
    for (int f = 0; f < 2; f++) {
        if (alsa_hw_any(pcm, hw) < 0) continue;
        if (alsa_hw_set_access(pcm, hw, ALSA_ACCESS_RW_INTERLEAVED) < 0) continue;
        if (alsa_hw_set_format(pcm, hw, fmts[f]) < 0) continue;
        unsigned int r = rate;
        int dir = 0;
        if (alsa_hw_set_rate_near(pcm, hw, &r, &dir) < 0) continue;
        if (alsa_hw_set_channels(pcm, hw, channels) < 0) continue;
        snd_pcm_uframes_t per = period;
        dir = 0;
        alsa_hw_set_period_near(pcm, hw, &per, &dir);
        snd_pcm_uframes_t buf_sz = period * 4;
        alsa_hw_set_buf_near(pcm, hw, &buf_sz);
        rc = alsa_hw(pcm, hw);
        if (rc == 0) {
            chosen = fmts[f];
            if (in_out_rate) *in_out_rate = r;
            break;
        }
    }
    alsa_hw_free(hw);
    if (chosen < 0 || alsa_prepare(pcm) < 0) {
        fprintf(stderr, "jarvis-vqe: alsa hw_params failed on %s (ch=%u rate=%u)\n", dev, channels, rate);
        alsa_close(pcm);
        return NULL;
    }
    *out_fmt = chosen;
    return pcm;
}

static int do_selftest(const char *preset, const char *models_dir) {
    uint32_t mics = 0, spks = 0, in_rate = 0, out_rate = 0, chunk = 0;
    char chosen_preset[64] = {0};
    void *vqe = init_vqe_auto(preset, models_dir, chosen_preset, sizeof(chosen_preset),
                              &mics, &spks, &in_rate, &out_rate, &chunk);
    if (!vqe) {
        printf("{\"ok\":false,\"error\":\"init_vqe failed\"}\n");
        return 1;
    }

    float *mic_buf = calloc((size_t)mics * chunk, sizeof(float));
    float *spk_buf = spks ? calloc((size_t)spks * chunk, sizeof(float)) : NULL;
    if (!mic_buf || (spks && !spk_buf)) {
        vqe_free(vqe);
        free(mic_buf);
        free(spk_buf);
        return 2;
    }

    float peak_raw = 0.0f, peak_vqe = 0.0f;
    size_t raw_frames = 0, vqe_frames = 0;
    uint64_t sample_idx = 0;
    for (int f = 0; f < 25; f++) {
        for (uint32_t s = 0; s < chunk; s++, sample_idx++) {
            float val = 0.5f * sinf(2.0f * 3.14159265f * 440.0f * (float)sample_idx / (float)in_rate);
            mic_buf[(size_t)s * mics] = val;
            for (uint32_t c = 1; c < mics; c++) mic_buf[(size_t)s * mics + c] = val * 0.25f;
        }
        void *err = vqe_process(vqe, mic_buf, (size_t)mics * chunk,
                                spk_buf ? spk_buf : mic_buf, (size_t)spks * chunk);
        if (err) {
            log_vqe_err("selftest Process", err);
            vqe_free(vqe);
            free(mic_buf);
            free(spk_buf);
            return 3;
        }
        const float *rp = NULL;
        size_t rn = 0;
        err = vqe_get_out(vqe, 1, 0, &rp, &rn);
        if (!err && rp && rn > 0) {
            raw_frames = rn;
            for (size_t i = 0; i < rn; i++) {
                float a = fabsf(rp[i]);
                if (a > peak_raw) peak_raw = a;
            }
        } else if (err && vqe_err_free) vqe_err_free(err);

        const float *vp = NULL;
        size_t vn = 0;
        err = vqe_get_out(vqe, 6, 0, &vp, &vn);
        if (!err && vp && vn > 0) {
            vqe_frames = vn;
            for (size_t i = 0; i < vn; i++) {
                float a = fabsf(vp[i]);
                if (a > peak_vqe) peak_vqe = a;
            }
        } else if (err && vqe_err_free) vqe_err_free(err);
    }

    if (vqe_set_vol) {
        void *e = vqe_set_vol(vqe, 5);
        if (e) log_vqe_err("selftest SetSpeakerVolume", e);
    }
    if (vqe_set_asr) {
        void *e = vqe_set_asr(vqe, 1);
        if (e) log_vqe_err("selftest SetASRMode", e);
    }

    int32_t doa = -1;
    if (vqe_get_doa) {
        void *e = vqe_get_doa(vqe, &doa);
        if (e && vqe_err_free) vqe_err_free(e);
    }
    const float *health = NULL;
    size_t health_n = 0;
    if (vqe_get_health) {
        void *e = vqe_get_health(vqe, &health, &health_n);
        if (e) {
            if (vqe_err_free) vqe_err_free(e);
            health = NULL;
            health_n = 0;
        }
    }

    printf("{\"ok\":true,\"preset\":\"%s\",\"mics\":%u,\"spks\":%u,\"in_rate\":%u,"
           "\"out_rate\":%u,\"chunk\":%u,\"raw_frames\":%u,\"vqe_frames\":%u,"
           "\"peak_raw\":%.4f,\"peak_vqe\":%.4f,\"doa\":%d,\"health_count\":%u}\n",
           chosen_preset, mics, spks, in_rate, out_rate, chunk,
           (unsigned)raw_frames, (unsigned)vqe_frames, peak_raw, peak_vqe,
           (int)doa, (unsigned)health_n);

    vqe_free(vqe);
    free(mic_buf);
    free(spk_buf);
    return (raw_frames > 0 && vqe_frames > 0 && peak_raw > 0.01f) ? 0 : 4;
}

static void mark_seen_once(int *seen_written, const char *seen_path,
                           const char *preset, const char *used_dev,
                           unsigned int total_ch, unsigned int in_rate, int fallback_raw) {
    if (*seen_written || !seen_path || !seen_path[0]) return;
    int sfd = open(seen_path, O_WRONLY | O_CREAT | O_TRUNC | O_CLOEXEC, 0644);
    if (sfd >= 0) {
        char line[256];
        int ln = snprintf(line, sizeof(line),
                          "vqe %s dev=%s ch=%u rate=%u fallback=%d\n",
                          preset ? preset : "", used_dev ? used_dev : "",
                          total_ch, in_rate, fallback_raw);
        if (ln > 0) {
            size_t wlen = (size_t)ln < sizeof(line) ? (size_t)ln : sizeof(line) - 1;
            ssize_t wr = write(sfd, line, wlen);
            (void)wr;
        }
        close(sfd);
    }
    *seen_written = 1;
}

int main(int argc, char **argv) {
    const char *preset = DEFAULT_PRESET;
    const char *device = DEFAULT_DEVICE;
    const char *models = DEFAULT_MODELS;
    const char *mic_sock_path = DEFAULT_MIC_SOCK;
    const char *raw_sock_path = DEFAULT_RAW_SOCK;
    const char *ctl_sock_path = DEFAULT_CTL_SOCK;
    int selftest = 0;
    int parent_die = 0;
    int dev_explicit = 0;

    for (int i = 1; i < argc; i++) {
        if (strcmp(argv[i], "--selftest") == 0) selftest = 1;
        else if (strcmp(argv[i], "--parent-die") == 0) parent_die = 1;
        else if (strcmp(argv[i], "--preset") == 0 && i + 1 < argc) preset = argv[++i];
        else if (strcmp(argv[i], "--device") == 0 && i + 1 < argc) {
            device = argv[++i];
            dev_explicit = 1;
        }
        else if (strcmp(argv[i], "--models") == 0 && i + 1 < argc) models = argv[++i];
        else if (strcmp(argv[i], "--mic-sock") == 0 && i + 1 < argc) mic_sock_path = argv[++i];
        else if (strcmp(argv[i], "--raw-sock") == 0 && i + 1 < argc) raw_sock_path = argv[++i];
        else if (strcmp(argv[i], "--ctl-sock") == 0 && i + 1 < argc) ctl_sock_path = argv[++i];
    }

    if (!dev_explicit) {
        const char *env_dev = getenv("JARVIS_VQE_DEVICE");
        if (env_dev && *env_dev) device = env_dev;
    }

    if (parent_die) {
        pid_t ppid = getppid();
        if (prctl(PR_SET_PDEATHSIG, SIGTERM) == 0 && getppid() != ppid) _exit(1);
    }

    signal(SIGTERM, on_signal);
    signal(SIGINT, on_signal);
    signal(SIGPIPE, SIG_IGN);

    int vqe_lib_ok = (load_vqe_libs() == 0);

    if (selftest) {
        if (!vqe_lib_ok) return 2;
        return do_selftest(preset, models);
    }

    if (load_alsa_lib() != 0) return 2;

    uint32_t mics = 4, spks = 2, in_rate = 48000, out_rate = 16000, chunk = 512;
    char chosen_preset[64] = {0};
    void *vqe = NULL;
    if (vqe_lib_ok) {
        vqe = init_vqe_auto(preset, models, chosen_preset, sizeof(chosen_preset),
                            &mics, &spks, &in_rate, &out_rate, &chunk);
    } else {
        snprintf(chosen_preset, sizeof(chosen_preset), "raw");
    }

    int fallback_raw = 0;
    unsigned int total_ch = mics + spks;
    int alsa_fmt = ALSA_FORMAT_S16_LE;
    const char *used_dev = device;
    snd_pcm_t *pcm = NULL;

    if (vqe) {
        unsigned int actual_rate = in_rate;
        pcm = open_alsa_capture(device, &actual_rate, total_ch, chunk, &alsa_fmt);
        if (!pcm && strcmp(device, "default") != 0) {
            fprintf(stderr, "jarvis-vqe: пробую ALSA 'default'...\n");
            actual_rate = in_rate;
            pcm = open_alsa_capture("default", &actual_rate, total_ch, chunk, &alsa_fmt);
            if (pcm) used_dev = "default";
        }
        if (pcm) in_rate = actual_rate;
    }

    if (!pcm) {
        if (vqe) {
            fprintf(stderr, "jarvis-vqe: не удалось открыть %u каналов ALSA, fallback raw capture\n", total_ch);
            vqe_free(vqe);
            vqe = NULL;
        } else {
            fprintf(stderr, "jarvis-vqe: VQE init не удался — переход в сырой ALSA capture 16 кГц\n");
        }
        fallback_raw = 1;
        mics = 1;
        spks = 0;
        const char *raw_devs[4] = { device, "default", "plughw:0,1", "hw:0,1" };
        const unsigned int raw_rates[2] = { 16000, 48000 };
        const unsigned int raw_chs[5] = { 1, 2, 4, 6, 8 };
        for (int di = 0; di < 4 && !pcm; di++) {
            const char *cand = raw_devs[di];
            if (!cand || !*cand) continue;
            int dup = 0;
            for (int dj = 0; dj < di; dj++) {
                if (raw_devs[dj] && strcmp(raw_devs[dj], cand) == 0) {
                    dup = 1;
                    break;
                }
            }
            if (dup) continue;
            for (int ri = 0; ri < 2 && !pcm; ri++) {
                for (int ci = 0; ci < 5 && !pcm; ci++) {
                    unsigned int try_rate = raw_rates[ri];
                    snd_pcm_uframes_t try_period = try_rate / 100;
                    snd_pcm_t *p = open_alsa_capture(cand, &try_rate, raw_chs[ci], try_period, &alsa_fmt);
                    if (p) {
                        pcm = p;
                        used_dev = cand;
                        in_rate = try_rate;
                        total_ch = raw_chs[ci];
                    }
                }
            }
        }
        if (!pcm) return 3;
        unsigned int r0 = in_rate >= 16000 ? (in_rate / 16000) : 1;
        if (r0 == 0) r0 = 1;
        chunk = 160 * r0;
    }

    unsigned int raw_ch = 0;
    const char *env_raw_ch = getenv("JARVIS_VQE_RAW_CH");
    if (env_raw_ch && *env_raw_ch) {
        int rc_idx = atoi(env_raw_ch);
        if (rc_idx >= 0 && (unsigned int)rc_idx < total_ch) {
            raw_ch = (unsigned int)rc_idx;
        }
    }

    struct sockaddr_un mic_dst, raw_dst;
    socklen_t mic_len = 0, raw_len = 0;
    int mic_fd = open_dgram_dest(mic_sock_path, &mic_dst, &mic_len);
    int raw_fd = open_dgram_dest(raw_sock_path, &raw_dst, &raw_len);
    int ctl_fd = open_ctl_socket(ctl_sock_path);

    char seen_path[256] = {0};
    size_t mlen = strlen(mic_sock_path);
    if (mlen > 0 && mlen + 6 <= sizeof(seen_path)) {
        memcpy(seen_path, mic_sock_path, mlen);
        memcpy(seen_path + mlen, ".seen", 6);
        unlink(seen_path);
    }
    int seen_written = 0;

    size_t raw_bytes_per_sample = (alsa_fmt == ALSA_FORMAT_S32_LE) ? 4 : 2;
    uint8_t *alsa_buf = malloc((size_t)chunk * total_ch * raw_bytes_per_sample);
    float *mic_buf = malloc((size_t)mics * chunk * sizeof(float));
    float *spk_buf = spks ? malloc((size_t)spks * chunk * sizeof(float)) : NULL;
    int16_t *down_buf = malloc((size_t)chunk * sizeof(int16_t));
    if (!alsa_buf || !mic_buf || (spks && !spk_buf) || !down_buf) return 4;

    vqe_state_t st = {
        .vqe = vqe,
        .preset = chosen_preset,
        .volume = 5,
        .asr_mode = 0,
        .muted = 0,
        .fallback_raw = fallback_raw,
    };
    fprintf(stderr, "jarvis-vqe: запущен (preset=%s, alsa=%s ch=%u rate=%u fmt=%s, fallback=%d)\n",
            chosen_preset, used_dev, total_ch, in_rate,
            alsa_fmt == ALSA_FORMAT_S32_LE ? "s32" : "s16", fallback_raw);

    unsigned int ratio = in_rate >= 16000 ? (in_rate / 16000) : 1;
    if (ratio == 0) ratio = 1;

    while (g_running) {
        poll_ctl(ctl_fd, &st);

        snd_pcm_sframes_t got = alsa_readi(pcm, alsa_buf, chunk);
        if (got < 0) {
            st.xruns++;
            int rec = alsa_recover(pcm, (int)got, 1);
            if (rec < 0) {
                usleep(20000);
                alsa_prepare(pcm);
            }
            continue;
        }
        if ((uint32_t)got != chunk) continue;
        st.frames++;

        if (st.vqe) {
            const float inv16 = 1.0f / 32768.0f;
            const float inv32 = 1.0f / 2147483648.0f;
            if (alsa_fmt == ALSA_FORMAT_S32_LE) {
                const int32_t *src = (const int32_t *)alsa_buf;
                for (uint32_t i = 0; i < chunk; i++) {
                    for (uint32_t c = 0; c < mics; c++)
                        mic_buf[(size_t)i * mics + c] = (float)src[(size_t)i * total_ch + c] * inv32;
                    for (uint32_t c = 0; c < spks; c++)
                        spk_buf[(size_t)i * spks + c] = (float)src[(size_t)i * total_ch + mics + c] * inv32;
                }
            } else {
                const int16_t *src = (const int16_t *)alsa_buf;
                for (uint32_t i = 0; i < chunk; i++) {
                    for (uint32_t c = 0; c < mics; c++)
                        mic_buf[(size_t)i * mics + c] = (float)src[(size_t)i * total_ch + c] * inv16;
                    for (uint32_t c = 0; c < spks; c++)
                        spk_buf[(size_t)i * spks + c] = (float)src[(size_t)i * total_ch + mics + c] * inv16;
                }
            }

            void *err = vqe_process(st.vqe, mic_buf, (size_t)mics * chunk,
                                    spk_buf ? spk_buf : mic_buf, (size_t)spks * chunk);
            if (err) {
                log_vqe_err("Process", err);
                continue;
            }

            const float *vqe0 = NULL;
            size_t vqe0_n = 0;
            err = vqe_get_out(st.vqe, 6, 0, &vqe0, &vqe0_n);
            if (!err && vqe0 && vqe0_n > 0 && vqe0_n <= 4096) {
                if (send_pcm_f32(mic_fd, &mic_dst, mic_len, vqe0, vqe0_n, st.muted)) {
                    mark_seen_once(&seen_written, seen_path, chosen_preset, used_dev, total_ch, in_rate, fallback_raw);
                }
            } else if (err && vqe_err_free) vqe_err_free(err);

            if (raw_fd >= 0) {
                const float *raw0 = NULL;
                size_t raw0_n = 0;
                err = vqe_get_out(st.vqe, 1, 0, &raw0, &raw0_n);
                if (!err && raw0 && raw0_n > 0 && raw0_n <= 4096) {
                    send_pcm_f32(raw_fd, &raw_dst, raw_len, raw0, raw0_n, 0);
                } else if (err && vqe_err_free) vqe_err_free(err);
            }
        } else {
            size_t out_n = 0;
            if (alsa_fmt == ALSA_FORMAT_S32_LE) {
                const int32_t *src = (const int32_t *)alsa_buf;
                for (uint32_t i = 0; i < chunk; i += ratio) {
                    down_buf[out_n++] = (int16_t)(src[(size_t)i * total_ch + raw_ch] >> 16);
                }
            } else {
                const int16_t *src = (const int16_t *)alsa_buf;
                for (uint32_t i = 0; i < chunk; i += ratio) {
                    down_buf[out_n++] = src[(size_t)i * total_ch + raw_ch];
                }
            }
            if (send_pcm_s16(mic_fd, &mic_dst, mic_len, down_buf, out_n, st.muted)) {
                mark_seen_once(&seen_written, seen_path, chosen_preset, used_dev, total_ch, in_rate, fallback_raw);
            }
            send_pcm_s16(raw_fd, &raw_dst, raw_len, down_buf, out_n, 0);
        }
    }

    if (ctl_fd >= 0) {
        close(ctl_fd);
        unlink(ctl_sock_path);
    }
    if (mic_fd >= 0) close(mic_fd);
    if (raw_fd >= 0) close(raw_fd);
    alsa_close(pcm);
    if (vqe) vqe_free(vqe);
    free(alsa_buf);
    free(mic_buf);
    free(spk_buf);
    free(down_buf);
    return 0;
}
