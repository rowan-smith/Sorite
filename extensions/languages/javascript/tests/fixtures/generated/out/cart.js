"use strict";
Object.defineProperty(exports, "__esModule", { value: true });
exports.Cart = void 0;
class Cart {
    constructor() {
        this.lines = [];
    }
    add(line) {
        if (line.quantity <= 0) {
            throw new Error(`bad quantity for ${line.sku}`);
        }
        this.lines.push(line);
    }
    total() {
        let sum = 0;
        for (const line of this.lines) {
            sum += line.quantity * line.price;
        }
        return sum;
    }
}
exports.Cart = Cart;
//# sourceMappingURL=cart.js.map