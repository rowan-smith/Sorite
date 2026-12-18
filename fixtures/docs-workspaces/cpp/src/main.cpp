#include <cstdio>

#include "prices.h"

int main() {
    std::vector<Item> basket{{"tea", 1250}, {"biscuits", 2034}};
    long total = basket_total(basket);
    std::printf("Total: %ld.%02ld\n", total / 100, total % 100);
    return 0;
}
