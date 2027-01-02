#ifndef OMNIRT_H
#define OMNIRT_H

// On wasm32, pointers and unsigned lengths are both i32. Lengths count bytes.
#define OMNIRT_IMPORT(name) __attribute__((import_module("omnirt"), import_name(#name)))

OMNIRT_IMPORT(log)
void omnirt_log(const char *text, unsigned len);

OMNIRT_IMPORT(storage_get)
int omnirt_storage_get(const char *key, unsigned key_len, void *buf, unsigned buf_len);

OMNIRT_IMPORT(storage_set)
int omnirt_storage_set(const char *key, unsigned key_len, const void *value, unsigned value_len);

OMNIRT_IMPORT(storage_delete)
int omnirt_storage_delete(const char *key, unsigned key_len);

OMNIRT_IMPORT(data_point_get)
int omnirt_data_point_get(const char *name, unsigned name_len, char *buf, unsigned buf_len);

OMNIRT_IMPORT(clock_now)
unsigned omnirt_clock_now(void);

OMNIRT_IMPORT(input_get)
int omnirt_input_get(void *buf, unsigned buf_len);

OMNIRT_IMPORT(output_set)
int omnirt_output_set(const void *output, unsigned len);

#undef OMNIRT_IMPORT
#endif
