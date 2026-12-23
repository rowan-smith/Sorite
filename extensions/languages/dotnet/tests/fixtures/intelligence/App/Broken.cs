// What a file that does not compile still says. The markers are those of
// Shapes.cs; the errors are the compiler's documented ones.
using System.Linq;

namespace App; //: module App -

public static class Broken //: class Broken App
{
    public static int Wrong() => "text"; //: method Wrong Broken //! CS0029
    public static int Missing() => Nowhere(); //: method Missing Broken //! CS0103

    public static void After(int[] numbers) //: method After Broken
    {
        //= method sequence int | Where streaming sequence int | Count reduces value -
        var many = numbers.Where(n => n > 1).Count();
        var unfinished = numbers. //! CS1001 //! CS1002
    }

    public static void Last() { } //: method Last Broken
}
