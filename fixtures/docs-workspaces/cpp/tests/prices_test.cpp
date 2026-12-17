#include <cstdio>
#include <cstring>

#include "prices.h"

static int check(bool ok, const char* name) {
    std::printf("%s: %s\n", name, ok ? "ok" : "FAILED");
    return ok ? 0 : 1;
}

int main(int argc, char** argv) {
    const char* only = argc > 1 ? argv[1] : nullptr;
    int failed = 0;
    if (!only || std::strcmp(only, "adds_vat") == 0)
        failed += check(with_vat(1000) == 1200, "adds_vat");
    if (!only || std::strcmp(only, "totals_a_basket") == 0)
        failed += check(basket_total({{"tea", 500}, {"cake", 250}}) == 900, "totals_a_basket");
    if (!only || std::strcmp(only, "a_discount_rounds_down") == 0)
        failed += check(discounted(999, 10) == 899, "a_discount_rounds_down");
    return failed;
}
