// Reviewed expectations for declarations, definitions, references and
// diagnostics (ADR 0108 stage 2). They were written from the C#
// specification before any provider was run.
//
//   //: kind name container       a declaration on this line
//   //> name => text              the last use of `name` on this line is
//                                 declared on the line containing `text`
//   //> name#1 => text            the same for the first use
//   //! code                      the compiler reports this on this line
using System;
using Model;
using Money = System.Decimal; //: - Money -

namespace App; //: module App -

public interface IShape //: interface IShape App
{
    double Area(); //: method Area IShape
}

public enum Corner { None, Round } //: enum Corner App ; variant None Corner ; variant Round Corner

public abstract partial class Shape : IShape //: class Shape App
{
    public const int Limit = 10; //: constant Limit Shape
    private readonly string name; //: field name Shape
    public event EventHandler? Changed; //: event Changed Shape

    protected Shape(string name) //: constructor Shape Shape
    {
        this.name = name; //> name#1 => private readonly string name //> name => Shape(string name)
    }

    public string Name => name; //: property Name Shape //> name => private readonly string name
    public abstract double Area(); //: method Area Shape
}

public abstract partial class Shape //: class Shape App
{
    // Two of the same name: only the argument decides.
    public static int Twice(int value) => value * 2; //: method Twice Shape
    public static string Twice(string value) => value + value; //: method Twice Shape
    public static T Same<T>(T value) => value; //: method Same Shape
    public string this[int index] => name; //: property this[] Shape //> name => private readonly string name
    public static Shape operator +(Shape a, Shape b) => a; //: operator + Shape
}

public sealed class Circle(double radius) : Shape("circle") //: class Circle App
{
    public override double Area() => Math.PI * radius * radius; //: method Area Circle

    private struct Centre { public int X; } //: struct Centre Circle ; field X Centre
}

public record Point(int X, int Y); //: class Point App ; property X Point ; property Y Point

public static class Uses //: class Uses App
{
    private static readonly int value = 1; //: field value Uses

    public static void Run(Order order) //: method Run Uses
    {
        var number = Shape.Twice(2); //> Twice => Twice(int value)
        var text = Shape.Twice("2"); //> Twice => Twice(string value)
        // A local hides the field of the same name.
        var value = Shape.Same(3); //> Same => T Same<T>
        Console.WriteLine(value); //> value => var value = Shape.Same(3)
        Money price = order.Price(); //> Money => using Money //> Price => decimal Price() => Total
        /* 😀 é */ var площадь = new Circle(1).Area(); //> Area => override double Area
        int Local(int step) => step + number; //> number => var number =
        Local(Uses.value); //> value => readonly int value //> Local => int Local(int step)
    }

#if NET10_0_OR_GREATER
    public static void OnlyHere() { } //: method OnlyHere Uses
#else
    public static void OnlyElsewhere() { }
#endif
}
