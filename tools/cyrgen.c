/*
 * cyrgen — генератор случайной кириллицы, сжатой gzip до заданного размера.
 *
 * Режимы:
 *   chars (по умолчанию) — равномерно случайные кириллические символы.
 *   words               — случайные слова из небольшого словаря; сжимается
 *                         намного сильнее, поэтому символов в 100 КиБ больше.
 *
 * Сборка: gcc -O2 -o cyrgen tools/cyrgen.c -lz
 * Пример: ./cyrgen -o cyr-100k.gz -k 100
 *         gzip -dc cyr-100k.gz | wc -m
 */

#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>
#include <zlib.h>

#define INPUT_CAP 16384
#define OUTPUT_CAP 32768
#define FINAL_MARGIN 2048

typedef struct {
    uint64_t s[2];
} rng_t;

static uint64_t rng_next(rng_t *r) {
    uint64_t s1 = r->s[0];
    const uint64_t s0 = r->s[1];
    r->s[0] = s0;
    s1 ^= s1 << 23;
    r->s[1] = s1 ^ s0 ^ (s1 >> 17) ^ (s0 >> 26);
    return r->s[1] + s0;
}

static uint32_t rng_bounded(rng_t *r, uint32_t n) {
    uint32_t threshold = (uint32_t)(-n) % n;
    for (;;) {
        uint32_t v = (uint32_t)(rng_next(r) >> 32);
        if (v >= threshold) {
            return v % n;
        }
    }
}

static void rng_seed(rng_t *r, uint64_t seed) {
    for (int i = 0; i < 16; i++) {
        seed += 0x9E3779B97F4A7C15ULL;
        uint64_t z = seed;
        z = (z ^ (z >> 30)) * 0xBF58476D1CE4E5B9ULL;
        z = (z ^ (z >> 27)) * 0x94D049BB133111EBULL;
        z ^= z >> 31;
        r->s[i & 1] ^= z;
    }
    if (r->s[0] == 0 && r->s[1] == 0) {
        r->s[0] = 0x123456789ABCDEF0ULL;
        r->s[1] = 0x0FEDCBA987654321ULL;
    }
    for (int i = 0; i < 8; i++) {
        rng_next(r);
    }
}

static size_t utf8_encode(uint32_t cp, char *out) {
    if (cp < 0x80) {
        out[0] = (char)cp;
        return 1;
    }
    if (cp < 0x800) {
        out[0] = (char)(0xC0 | (cp >> 6));
        out[1] = (char)(0x80 | (cp & 0x3F));
        return 2;
    }
    if (cp < 0x10000) {
        out[0] = (char)(0xE0 | (cp >> 12));
        out[1] = (char)(0x80 | ((cp >> 6) & 0x3F));
        out[2] = (char)(0x80 | (cp & 0x3F));
        return 3;
    }
    out[0] = (char)(0xF0 | (cp >> 18));
    out[1] = (char)(0x80 | ((cp >> 12) & 0x3F));
    out[2] = (char)(0x80 | ((cp >> 6) & 0x3F));
    out[3] = (char)(0x80 | (cp & 0x3F));
    return 4;
}

static size_t utf8_count(const char *s) {
    size_t n = 0;
    for (; *s != '\0'; s++) {
        if (((unsigned char)*s & 0xC0) != 0x80) {
            n++;
        }
    }
    return n;
}

static uint32_t pick_russian(rng_t *r) {
    uint32_t n = rng_bounded(r, 66);
    if (n < 32) {
        return 0x0410 + n;
    }
    if (n < 64) {
        return 0x0430 + (n - 32);
    }
    return n == 64 ? 0x0401 : 0x0451;
}

static const uint16_t EXTENDED[] = {
    0x0402, 0x0452, 0x0403, 0x0453, 0x0404, 0x0454, 0x0405, 0x0455,
    0x0406, 0x0456, 0x0407, 0x0457, 0x0408, 0x0458, 0x0409, 0x0459,
    0x040A, 0x045A, 0x040B, 0x045B, 0x040C, 0x045C, 0x040E, 0x045E,
    0x040F, 0x045F, 0x0462, 0x0463, 0x0466, 0x0467, 0x046A, 0x046B,
    0x0472, 0x0473, 0x0474, 0x0475, 0x047E, 0x047F, 0x0480, 0x0481,
    0x048C, 0x048D, 0x0490, 0x0491, 0x0492, 0x0493, 0x049A, 0x049B,
    0x04A2, 0x04A3, 0x04AE, 0x04AF, 0x04BA, 0x04BB, 0x04C0, 0x04CF,
    0x04D8, 0x04D9, 0x04E8, 0x04E9, 0x04F6, 0x04F7,
};

static uint32_t pick_full(rng_t *r) {
    size_t ext = sizeof(EXTENDED) / sizeof(EXTENDED[0]);
    uint32_t n = rng_bounded(r, (uint32_t)(66 + ext));
    if (n < 66) {
        return pick_russian(r);
    }
    return EXTENDED[n - 66];
}

static const char *WORDS[] = {
    "бром", "мтк", "чип", "дамп", "образ", "раздел", "кабель", "режим",
    "связь", "плата", "память", "загрузка", "телефон", "прошивка",
    "предзагрузчик", "устройство", "порт", "ядро", "данные", "проверка",
    "поиск", "сброс", "команда", "журнал",
};

static size_t fill_chars(char *buf, size_t cap, rng_t *r, int full,
                         uint64_t *chars) {
    size_t used = 0;
    while (used < cap) {
        uint32_t cp = full ? pick_full(r) : pick_russian(r);
        char tmp[4];
        size_t n = utf8_encode(cp, tmp);
        if (used + n > cap) {
            break;
        }
        memcpy(buf + used, tmp, n);
        used += n;
        (*chars)++;
    }
    return used;
}

static size_t fill_words(char *buf, size_t cap, rng_t *r, uint64_t *chars,
                         uint64_t *words_out) {
    size_t used = 0;
    size_t nwords = sizeof(WORDS) / sizeof(WORDS[0]);
    while (used + 64 <= cap) {
        const char *w = WORDS[rng_bounded(r, (uint32_t)nwords)];
        size_t wl = strlen(w);
        memcpy(buf + used, w, wl);
        used += wl;
        (*chars) += utf8_count(w);
        (*words_out)++;
        if ((*words_out % 12) == 0) {
            buf[used++] = '\n';
        } else {
            buf[used++] = ' ';
        }
        (*chars)++;
    }
    return used;
}

static void usage(const char *argv0) {
    fprintf(stderr,
            "Использование: %s [-o файл] [-k КиБ] [-m chars|words]\n"
            "                  [-a russian|full] [-s seed] [-u]\n\n"
            "  -o FILE   выходной файл (по умолчанию cyrillic-<k>k.txt/.gz)\n"
            "  -k KiB    лимит размера (по умолчанию 230)\n"
            "  -m MODE   chars — случайные символы, words — случайные слова\n"
            "  -a SET    russian (66 букв) или full (расширенная кириллица)\n"
            "  -s SEED   seed в hex/десятичном виде для повторяемости\n"
            "  -u, --raw писать без сжатия (plain UTF-8)\n",
            argv0);
}

int main(int argc, char **argv) {
    const char *out_path = NULL;
    char default_path[64];
    long kib = 230;
    int words_mode = 0;
    int full = 0;
    int raw = 0;
    int have_seed = 0;
    uint64_t seed = 0;

    for (int i = 1; i < argc; i++) {
        if (strcmp(argv[i], "-o") == 0 && i + 1 < argc) {
            out_path = argv[++i];
        } else if (strcmp(argv[i], "-k") == 0 && i + 1 < argc) {
            kib = strtol(argv[++i], NULL, 10);
        } else if (strcmp(argv[i], "-m") == 0 && i + 1 < argc) {
            const char *m = argv[++i];
            if (strcmp(m, "words") == 0) {
                words_mode = 1;
            } else if (strcmp(m, "chars") == 0) {
                words_mode = 0;
            } else {
                fprintf(stderr, "неизвестный режим: %s\n", m);
                return 2;
            }
        } else if (strcmp(argv[i], "-a") == 0 && i + 1 < argc) {
            const char *a = argv[++i];
            if (strcmp(a, "full") == 0) {
                full = 1;
            } else if (strcmp(a, "russian") == 0) {
                full = 0;
            } else {
                fprintf(stderr, "неизвестный алфавит: %s\n", a);
                return 2;
            }
        } else if (strcmp(argv[i], "-s") == 0 && i + 1 < argc) {
            seed = strtoull(argv[++i], NULL, 0);
            have_seed = 1;
        } else if (strcmp(argv[i], "-u") == 0 ||
                   strcmp(argv[i], "--raw") == 0) {
            raw = 1;
        } else if (strcmp(argv[i], "-h") == 0 || strcmp(argv[i], "--help") == 0) {
            usage(argv[0]);
            return 0;
        } else {
            usage(argv[0]);
            return 2;
        }
    }

    if (kib < 1) {
        fprintf(stderr, "размер должен быть >= 1 КиБ\n");
        return 2;
    }

    if (out_path == NULL) {
        snprintf(default_path, sizeof(default_path), "cyrillic-%ldk.%s", kib,
                 raw ? "txt" : "gz");
        out_path = default_path;
    }

    if (!have_seed) {
        FILE *ur = fopen("/dev/urandom", "rb");
        if (ur != NULL) {
            if (fread(&seed, sizeof(seed), 1, ur) != 1) {
                seed = (uint64_t)time(NULL) ^ ((uint64_t)getpid() << 32);
            }
            fclose(ur);
        } else {
            seed = (uint64_t)time(NULL) ^ ((uint64_t)getpid() << 32);
        }
    }

    rng_t rng;
    rng.s[0] = rng.s[1] = 0;
    rng_seed(&rng, seed);

    const size_t target = (size_t)kib * 1024;
    size_t margin = target / 8;
    if (margin > FINAL_MARGIN) {
        margin = FINAL_MARGIN;
    }
    if (margin < 128) {
        margin = 128;
    }
    FILE *out = fopen(out_path, "wb");
    if (out == NULL) {
        perror(out_path);
        return 1;
    }

    if (raw) {
        char in[INPUT_CAP];
        uint64_t chars = 0;
        uint64_t words = 0;
        uint64_t written = 0;

        while (written < target) {
            size_t cap = target - written;
            if (cap > sizeof(in)) {
                cap = sizeof(in);
            }
            if (cap < 4) {
                break;
            }
            size_t n = words_mode ? fill_words(in, cap, &rng, &chars, &words)
                                  : fill_chars(in, cap, &rng, full, &chars);
            if (n == 0) {
                break;
            }
            if (fwrite(in, 1, n, out) != n) {
                perror("fwrite");
                fclose(out);
                return 1;
            }
            written += n;
        }

        if (fclose(out) != 0) {
            perror("fclose");
            return 1;
        }

        printf("файл:       %s\n", out_path);
        printf("режим:      %s%s, без сжатия\n",
               words_mode ? "words" : "chars",
               (!words_mode && full) ? " / full" : "");
        printf("символов:   %llu\n", (unsigned long long)chars);
        printf("слов:       %llu\n", (unsigned long long)words);
        printf("размер:     %llu байт (%.1f КиБ), лимит %ld КиБ\n",
               (unsigned long long)written, (double)written / 1024.0, kib);
        printf("seed:       0x%016llX\n", (unsigned long long)seed);
        printf("проверка:   wc -m %s\n", out_path);
        return 0;
    }

    z_stream zs;
    memset(&zs, 0, sizeof(zs));
    if (deflateInit2(&zs, 9, Z_DEFLATED, 31, 8, Z_DEFAULT_STRATEGY) != Z_OK) {
        fprintf(stderr, "deflateInit2: ошибка\n");
        fclose(out);
        return 1;
    }

    char in[INPUT_CAP];
    unsigned char outbuf[OUTPUT_CAP];
    uint64_t chars = 0;
    uint64_t words = 0;
    uint64_t raw_bytes = 0;
    uint64_t compressed = 0;

    for (;;) {
        size_t cap = sizeof(in);
        if (target - (compressed < target ? compressed : target) < 32768) {
            cap = margin / 2;
            if (cap < 64) {
                cap = 64;
            }
            if (cap > 1024) {
                cap = 1024;
            }
        }
        size_t n = words_mode ? fill_words(in, cap, &rng, &chars, &words)
                              : fill_chars(in, cap, &rng, full, &chars);
        if (n == 0) {
            break;
        }
        raw_bytes += n;

        zs.next_in = (Bytef *)in;
        zs.avail_in = (uInt)n;
        while (zs.avail_in > 0) {
            zs.next_out = outbuf;
            zs.avail_out = OUTPUT_CAP;
            int ret = deflate(&zs, Z_SYNC_FLUSH);
            if (ret != Z_OK) {
                fprintf(stderr, "deflate: ошибка %d\n", ret);
                deflateEnd(&zs);
                fclose(out);
                return 1;
            }
            size_t produced = OUTPUT_CAP - zs.avail_out;
            if (fwrite(outbuf, 1, produced, out) != produced) {
                perror("fwrite");
                deflateEnd(&zs);
                fclose(out);
                return 1;
            }
            compressed += produced;
        }

        uInt pending = 0;
        int bits = 0;
        deflatePending(&zs, &pending, &bits);
        if (compressed + pending + margin >= target) {
            break;
        }
    }

    int ret;
    do {
        zs.next_out = outbuf;
        zs.avail_out = OUTPUT_CAP;
        ret = deflate(&zs, Z_FINISH);
        if (ret != Z_STREAM_END && ret != Z_OK) {
            fprintf(stderr, "deflate finish: ошибка %d\n", ret);
            deflateEnd(&zs);
            fclose(out);
            return 1;
        }
        size_t produced = OUTPUT_CAP - zs.avail_out;
        if (fwrite(outbuf, 1, produced, out) != produced) {
            perror("fwrite");
            deflateEnd(&zs);
            fclose(out);
            return 1;
        }
        compressed += produced;
    } while (ret != Z_STREAM_END);

    deflateEnd(&zs);
    if (fclose(out) != 0) {
        perror("fclose");
        return 1;
    }

    if (compressed > target) {
        fprintf(stderr,
                "предупреждение: архив %llu байт превысил лимит %llu байт\n",
                (unsigned long long)compressed, (unsigned long long)target);
    }

    printf("файл:       %s\n", out_path);
    printf("режим:      %s%s\n", words_mode ? "words" : "chars",
           (!words_mode && full) ? " / full" : "");
    printf("символов:   %llu\n", (unsigned long long)chars);
    printf("слов:       %llu\n", (unsigned long long)words);
    printf("raw:        %llu байт (%.1f КиБ)\n", (unsigned long long)raw_bytes,
           (double)raw_bytes / 1024.0);
    printf("gzip:       %llu байт (%.1f КиБ), лимит %ld КиБ\n",
           (unsigned long long)compressed, (double)compressed / 1024.0, kib);
    printf("seed:       0x%016llX\n", (unsigned long long)seed);
    printf("проверка:   gzip -dc %s | wc -m\n", out_path);
    return 0;
}
