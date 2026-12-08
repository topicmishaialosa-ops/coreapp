/*
 * mtk_hal.c - собственное C-ядро CoreApp.
 *
 * Реализует низкоуровневые части, которые не требуют USB-стека:
 *   - BROM-совместимые контрольные суммы (CRC-16/CCITT и CRC-32);
 *   - потоковое хэширование файлов payload/DA;
 *   - поиск MediaTek-устройств через sysfs (VID 0x0e8d);
 *   - поиск последовательных портов;
 *   - рекурсивный поиск payload/DA и выбор лучшего кандидата.
 *
 * Сам BROM handshake/DA upload выполняется через mtkclient (см. Rust-слой),
 * а этот модуль - "своя реализация" утилит и проверок.
 */

#include "mtk_hal.h"

#include <ctype.h>
#include <dirent.h>
#include <glob.h>
#include <limits.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/types.h>
#include <unistd.h>

#ifndef PATH_MAX
#define PATH_MAX 4096
#endif

static struct {
    uint64_t ops;
    int ready;
    char last_error[256];
} g_state;

static void set_error(const char *msg) {
    if (msg == NULL) {
        msg = "";
    }
    snprintf(g_state.last_error, sizeof(g_state.last_error), "%s", msg);
}

static void trim_nl(char *s) {
    if (s == NULL) {
        return;
    }
    s[strcspn(s, "\r\n")] = '\0';
}

/* Безопасное добавление к буферу с усечением. */
static void append(char *out, size_t outlen, size_t *used, const char *fmt, ...) {
    if (out == NULL || used == NULL || outlen == 0 || *used + 1 >= outlen) {
        return;
    }
    va_list ap;
    va_start(ap, fmt);
    int n = vsnprintf(out + *used, outlen - *used, fmt, ap);
    va_end(ap);
    if (n < 0) {
        return;
    }
    size_t add = (size_t)n;
    size_t room = outlen - *used - 1;
    if (add > room) {
        add = room;
    }
    *used += add;
    out[*used] = '\0';
}

static int read_first_line(const char *path, char *out, size_t outlen) {
    if (out == NULL || outlen == 0) {
        return 0;
    }
    out[0] = '\0';
    FILE *f = fopen(path, "r");
    if (f == NULL) {
        return 0;
    }
    if (fgets(out, (int)outlen, f) == NULL) {
        fclose(f);
        out[0] = '\0';
        return 0;
    }
    fclose(f);
    trim_nl(out);
    return 1;
}

/* ---------------- Контрольные суммы ---------------- */

uint16_t mtk_crc16(const uint8_t *data, size_t len) {
    uint16_t crc = 0xFFFF;
    if (data == NULL) {
        return crc;
    }
    for (size_t i = 0; i < len; i++) {
        crc ^= (uint16_t)data[i] << 8;
        for (int b = 0; b < 8; b++) {
            if (crc & 0x8000u) {
                crc = (uint16_t)((crc << 1) ^ 0x1021u);
            } else {
                crc = (uint16_t)(crc << 1);
            }
        }
    }
    return crc;
}

static uint32_t crc32_update(uint32_t crc, const uint8_t *data, size_t len) {
    for (size_t i = 0; i < len; i++) {
        crc ^= (uint32_t)data[i];
        for (int b = 0; b < 8; b++) {
            if (crc & 1u) {
                crc = (crc >> 1) ^ 0xEDB88320u;
            } else {
                crc >>= 1;
            }
        }
    }
    return crc;
}

uint32_t mtk_crc32(const uint8_t *data, size_t len) {
    if (data == NULL) {
        return 0;
    }
    return crc32_update(0xFFFFFFFFu, data, len) ^ 0xFFFFFFFFu;
}

/* ---------------- Хэширование файлов ---------------- */

int mtk_file_hash(const char *path, uint32_t *crc32_out, uint16_t *crc16_out,
                  uint64_t *size_out) {
    if (path == NULL || path[0] == '\0') {
        set_error("пустой путь к файлу");
        return 0;
    }
    FILE *f = fopen(path, "rb");
    if (f == NULL) {
        set_error("не удалось открыть файл");
        return 0;
    }

    uint8_t buf[1 << 16];
    uint32_t c32 = 0xFFFFFFFFu;
    uint16_t c16 = 0xFFFF;
    uint64_t total = 0;
    size_t n;

    while ((n = fread(buf, 1, sizeof(buf), f)) > 0) {
        c32 = crc32_update(c32, buf, n);
        for (size_t i = 0; i < n; i++) {
            c16 ^= (uint16_t)buf[i] << 8;
            for (int b = 0; b < 8; b++) {
                if (c16 & 0x8000u) {
                    c16 = (uint16_t)((c16 << 1) ^ 0x1021u);
                } else {
                    c16 = (uint16_t)(c16 << 1);
                }
            }
        }
        total += (uint64_t)n;
    }

    if (ferror(f)) {
        fclose(f);
        set_error("ошибка чтения файла");
        return 0;
    }
    fclose(f);

    if (crc32_out != NULL) {
        *crc32_out = c32 ^ 0xFFFFFFFFu;
    }
    if (crc16_out != NULL) {
        *crc16_out = c16;
    }
    if (size_out != NULL) {
        *size_out = total;
    }
    g_state.ops++;
    return 1;
}

/* ---------------- Поиск устройств ---------------- */

static int is_brom_pid(const char *pid) {
    if (pid == NULL) {
        return 0;
    }
    static const char *brom_pids[] = {"0003", "0004", "0006", "2000", "2001"};
    for (size_t i = 0; i < sizeof(brom_pids) / sizeof(brom_pids[0]); i++) {
        if (strcmp(pid, brom_pids[i]) == 0) {
            return 1;
        }
    }
    return 0;
}

int mtk_scan_usb(char *out, size_t outlen) {
    if (out == NULL || outlen == 0) {
        return -1;
    }
    out[0] = '\0';
    size_t used = 0;

    DIR *d = opendir("/sys/bus/usb/devices");
    if (d == NULL) {
        set_error("sysfs usb недоступен");
        append(out, outlen, &used, "sysfs usb недоступен");
        return -1;
    }

    int count = 0;
    struct dirent *e;
    while ((e = readdir(d)) != NULL) {
        if (e->d_name[0] == '.') {
            continue;
        }
        char path[PATH_MAX];
        char vid[16];

        snprintf(path, sizeof(path), "/sys/bus/usb/devices/%s/idVendor", e->d_name);
        if (!read_first_line(path, vid, sizeof(vid))) {
            continue;
        }
        if (strcmp(vid, "0e8d") != 0) {
            continue;
        }

        char pid[16] = "????";
        char man[128] = "";
        char prod[128] = "";

        snprintf(path, sizeof(path), "/sys/bus/usb/devices/%s/idProduct", e->d_name);
        read_first_line(path, pid, sizeof(pid));
        snprintf(path, sizeof(path), "/sys/bus/usb/devices/%s/manufacturer", e->d_name);
        read_first_line(path, man, sizeof(man));
        snprintf(path, sizeof(path), "/sys/bus/usb/devices/%s/product", e->d_name);
        read_first_line(path, prod, sizeof(prod));

        count++;
        append(out, outlen, &used, "%s vid:%s pid:%s mode:%s", e->d_name, vid, pid,
               is_brom_pid(pid) ? "BROM" : "other");
        if (man[0] != '\0') {
            append(out, outlen, &used, " manufacturer:%s", man);
        }
        if (prod[0] != '\0') {
            append(out, outlen, &used, " product:%s", prod);
        }
        append(out, outlen, &used, "\n");
    }
    closedir(d);

    if (count == 0) {
        append(out, outlen, &used, "MediaTek USB (VID 0e8d) не найден");
    }
    g_state.ops++;
    return count;
}

int mtk_scan_serial(char *out, size_t outlen) {
    if (out == NULL || outlen == 0) {
        return -1;
    }
    out[0] = '\0';
    size_t used = 0;
    int count = 0;

    const char *patterns[] = {"/dev/ttyACM*", "/dev/ttyUSB*", "/dev/mtk*", "/dev/COM*"};
    size_t npat = sizeof(patterns) / sizeof(patterns[0]);

    for (size_t i = 0; i < npat; i++) {
        glob_t g;
        memset(&g, 0, sizeof(g));
        if (glob(patterns[i], 0, NULL, &g) == 0) {
            for (size_t j = 0; j < g.gl_pathc; j++) {
                count++;
                append(out, outlen, &used, "%s\n", g.gl_pathv[j]);
            }
        }
        globfree(&g);
    }

    if (count == 0) {
        append(out, outlen, &used, "Последовательные порты MediaTek не найдены");
    }
    g_state.ops++;
    return count;
}

/* ---------------- Поиск payload/DA ---------------- */

struct best_payload {
    char path[PATH_MAX];
    uint64_t size;
    uint32_t crc32;
    int score;
};

static int score_name(const char *path) {
    const char *base = strrchr(path, '/');
    base = (base != NULL) ? base + 1 : path;

    char lower[PATH_MAX];
    size_t n = strlen(base);
    if (n >= sizeof(lower)) {
        n = sizeof(lower) - 1;
    }
    for (size_t i = 0; i < n; i++) {
        lower[i] = (char)tolower((unsigned char)base[i]);
    }
    lower[n] = '\0';

    if (strstr(lower, "payload") != NULL) {
        return 3;
    }
    if (strstr(lower, "da_") != NULL || strstr(lower, "_da") != NULL ||
        strstr(lower, "loader") != NULL) {
        return 2;
    }
    if (strstr(lower, ".bin") != NULL) {
        return 1;
    }
    return 0;
}

static void consider_file(const char *path, const struct stat *st,
                          struct best_payload *best) {
    int score = score_name(path);
    if (score == 0) {
        return;
    }
    uint64_t size = (uint64_t)st->st_size;
    if (score < best->score || (score == best->score && size <= best->size)) {
        return;
    }
    uint32_t crc = 0;
    uint16_t c16 = 0;
    uint64_t sz = 0;
    if (!mtk_file_hash(path, &crc, &c16, &sz)) {
        return;
    }
    best->score = score;
    best->size = sz;
    best->crc32 = crc;
    snprintf(best->path, sizeof(best->path), "%s", path);
}

static void walk_dir(const char *dir, int depth, struct best_payload *best) {
    if (depth > 8) {
        return;
    }
    DIR *d = opendir(dir);
    if (d == NULL) {
        return;
    }
    struct dirent *e;
    char path[PATH_MAX];
    while ((e = readdir(d)) != NULL) {
        if (strcmp(e->d_name, ".") == 0 || strcmp(e->d_name, "..") == 0) {
            continue;
        }
        if (e->d_name[0] == '.') {
            continue;
        }
        if (strcmp(e->d_name, "target") == 0 || strcmp(e->d_name, "node_modules") == 0 ||
            strcmp(e->d_name, "__pycache__") == 0) {
            continue;
        }
        int written = snprintf(path, sizeof(path), "%s/%s", dir, e->d_name);
        if (written < 0 || (size_t)written >= sizeof(path)) {
            continue;
        }
        struct stat st;
        if (lstat(path, &st) != 0) {
            continue;
        }
        if (S_ISDIR(st.st_mode)) {
            walk_dir(path, depth + 1, best);
        } else if (S_ISREG(st.st_mode)) {
            consider_file(path, &st, best);
        }
    }
    closedir(d);
}

int mtk_find_payload(const char *dir, char *out, size_t outlen,
                     uint64_t *size_out, uint32_t *crc32_out) {
    if (dir == NULL || out == NULL || outlen == 0) {
        return 0;
    }
    out[0] = '\0';

    struct best_payload best;
    memset(&best, 0, sizeof(best));
    walk_dir(dir, 0, &best);

    g_state.ops++;
    if (best.score == 0) {
        return 0;
    }
    snprintf(out, outlen, "%s", best.path);
    if (size_out != NULL) {
        *size_out = best.size;
    }
    if (crc32_out != NULL) {
        *crc32_out = best.crc32;
    }
    return 1;
}

int mtk_path_exists(const char *path) {
    if (path == NULL || path[0] == '\0') {
        return 0;
    }
    struct stat st;
    return stat(path, &st) == 0;
}

/* ---------------- Жизненный цикл ---------------- */

int mtk_core_init(void) {
    memset(&g_state, 0, sizeof(g_state));
    g_state.ready = 1;
    g_state.ops = 1;
    set_error("");
    return 1;
}

int mtk_core_ready(void) {
    return g_state.ready;
}

const char *mtk_core_version(void) {
    return MTK_HAL_VERSION;
}

void mtk_core_reset(void) {
    uint64_t keep = g_state.ops;
    memset(&g_state, 0, sizeof(g_state));
    g_state.ready = 1;
    g_state.ops = keep;
}

uint64_t mtk_core_ops(void) {
    return g_state.ops;
}

const char *mtk_core_last_error(void) {
    return g_state.last_error;
}
