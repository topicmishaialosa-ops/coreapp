#ifndef MTK_HAL_H
#define MTK_HAL_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define MTK_HAL_VERSION "0.1.0"

/* Инициализация/сброс C-ядра. Возвращает 1 при успехе. */
int mtk_core_init(void);
int mtk_core_ready(void);
const char *mtk_core_version(void);
void mtk_core_reset(void);
uint64_t mtk_core_ops(void);
const char *mtk_core_last_error(void);

/* BROM-совместимые контрольные суммы. */
uint16_t mtk_crc16(const uint8_t *data, size_t len);
uint32_t mtk_crc32(const uint8_t *data, size_t len);

/* Хэш файла (payload/DA). 1 = успех. */
int mtk_file_hash(const char *path, uint32_t *crc32_out, uint16_t *crc16_out,
                  uint64_t *size_out);

/* Сканирование MediaTek-устройств. Возвращает количество найденных. */
int mtk_scan_usb(char *out, size_t outlen);
int mtk_scan_serial(char *out, size_t outlen);

/* Рекурсивный поиск payload/DA-файла. 1 = найден. */
int mtk_find_payload(const char *dir, char *out, size_t outlen,
                     uint64_t *size_out, uint32_t *crc32_out);

int mtk_path_exists(const char *path);

#ifdef __cplusplus
}
#endif

#endif /* MTK_HAL_H */
