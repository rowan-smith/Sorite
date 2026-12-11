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
//# sourceMappingURL=data:application/json;base64,eyJ2ZXJzaW9uIjozLCJmaWxlIjoiY2FydC5qcyIsInNvdXJjZVJvb3QiOiIiLCJzb3VyY2VzIjpbIi4uL3NyYy9jYXJ0LnRzIl0sIm5hbWVzIjpbXSwibWFwcGluZ3MiOiI7OztBQU1BO0lBQUE7UUFDVSxVQUFLLEdBQVcsRUFBRSxDQUFDO0lBZ0I3QixDQUFDO0lBZEMsR0FBRyxDQUFDLElBQVU7UUFDWixJQUFJLElBQUksQ0FBQyxRQUFRLElBQUksQ0FBQyxFQUFFLENBQUM7WUFDdkIsTUFBTSxJQUFJLEtBQUssQ0FBQyxvQkFBb0IsSUFBSSxDQUFDLEdBQUcsRUFBRSxDQUFDLENBQUM7UUFDbEQsQ0FBQztRQUNELElBQUksQ0FBQyxLQUFLLENBQUMsSUFBSSxDQUFDLElBQUksQ0FBQyxDQUFDO0lBQ3hCLENBQUM7SUFFRCxLQUFLO1FBQ0gsSUFBSSxHQUFHLEdBQUcsQ0FBQyxDQUFDO1FBQ1osS0FBSyxNQUFNLElBQUksSUFBSSxJQUFJLENBQUMsS0FBSyxFQUFFLENBQUM7WUFDOUIsR0FBRyxJQUFJLElBQUksQ0FBQyxRQUFRLEdBQUcsSUFBSSxDQUFDLEtBQUssQ0FBQztRQUNwQyxDQUFDO1FBQ0QsT0FBTyxHQUFHLENBQUM7SUFDYixDQUFDO0NBQ0YiLCJzb3VyY2VzQ29udGVudCI6WyJleHBvcnQgaW50ZXJmYWNlIExpbmUge1xuICBza3U6IHN0cmluZztcbiAgcXVhbnRpdHk6IG51bWJlcjtcbiAgcHJpY2U6IG51bWJlcjtcbn1cblxuZXhwb3J0IGNsYXNzIENhcnQge1xuICBwcml2YXRlIGxpbmVzOiBMaW5lW10gPSBbXTtcblxuICBhZGQobGluZTogTGluZSk6IHZvaWQge1xuICAgIGlmIChsaW5lLnF1YW50aXR5IDw9IDApIHtcbiAgICAgIHRocm93IG5ldyBFcnJvcihgYmFkIHF1YW50aXR5IGZvciAke2xpbmUuc2t1fWApO1xuICAgIH1cbiAgICB0aGlzLmxpbmVzLnB1c2gobGluZSk7XG4gIH1cblxuICB0b3RhbCgpOiBudW1iZXIge1xuICAgIGxldCBzdW0gPSAwO1xuICAgIGZvciAoY29uc3QgbGluZSBvZiB0aGlzLmxpbmVzKSB7XG4gICAgICBzdW0gKz0gbGluZS5xdWFudGl0eSAqIGxpbmUucHJpY2U7XG4gICAgfVxuICAgIHJldHVybiBzdW07XG4gIH1cbn1cbiJdfQ==