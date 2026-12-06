#include <stdint.h>

/* 鍵つきの 64 ビットの混ぜ合わせ (bench の ffi_tags の課題)。鍵の定数は答案から見えないので、std では書き直せない。
 * Rust 版の課題は同じ変換を bench/tasks/ffi_tags/rust/tests.rs の mod cmix に持つ (変えるなら両方と試験の期待値を直す)。 */
uint64_t cmix_tag(uint64_t x) {
    x ^= 0x6a09e667f3bcc909ULL;
    x *= 0x9e3779b97f4a7c15ULL;
    x ^= x >> 31;
    x *= 0xbf58476d1ce4e5b9ULL;
    x ^= x >> 29;
    return x ^ 0x510e527fade682d1ULL;
}
