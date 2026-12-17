import { basketTotal } from "./prices.js";

const total = basketTotal([{ name: "tea", net: 1250 }, { name: "biscuits", net: 2034 }]);
console.log(`Total: ${(total / 100).toFixed(2)}`);
