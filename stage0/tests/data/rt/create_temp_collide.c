/* ksn_rt_sys_open の create = 3 (write_atomic の一時名): 埋めた名前が既にあれば、同じ幅で埋め直して作る。
 * sysrt.c を -DKSN_TEMP_RANDOM=test_random で翻訳し、乱数を決め打ちにして 2 回目の呼び出しで衝突させる。 */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
typedef long long i64; typedef unsigned long long u64; typedef unsigned char u8; typedef int i32;
i64 ksn_rt_sys_open(const u8 *p, u64 n, i32 create, i32 *e);
static int calls;
/* 1・2 回目は同じ並び (名前 aaaaaa)、3 回目からは別の並び (bbbbbb)。 */
i64 test_random(u8 *p, u64 n, i32 *e) { (void)e; memset(p, calls++ < 2 ? 0 : 1, n); return 0; }
int main(void) {
    char dir[] = "/tmp/ksn_ct_XXXXXX";
    if (!mkdtemp(dir)) return 2;
    char a[64], b[64];
    snprintf(a, sizeof a, "%s/fXXXXXX", dir);
    snprintf(b, sizeof b, "%s/fXXXXXX", dir);
    i32 e[2] = {0, 0};
    i64 fa = ksn_rt_sys_open((const u8 *)a, strlen(a), 3, e);
    i64 fb = ksn_rt_sys_open((const u8 *)b, strlen(b), 3, e);
    printf("%s %s %s calls=%d\n", fa >= 0 ? "ok" : "err", fb >= 0 ? "ok" : "err", strrchr(b, '/') + 1, calls);
    if (fa >= 0) close((int)fa);
    if (fb >= 0) close((int)fb);
    unlink(a); unlink(b); rmdir(dir);
    return 0;
}
int ksn_rt_argc; char **ksn_rt_argv;
