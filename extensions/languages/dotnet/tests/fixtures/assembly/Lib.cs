using System;
using System.Collections.Generic;

namespace Acme.Tools
{
    public class Calculator
    {
        private int total;
        public const string Name = "calc";
        public int Total { get { return total; } set { total = value; } }

        public int Add(int a, int b)
        {
            int sum = a + b;
            total += sum;
            return sum;
        }

        public int SafeDivide(int a, int b)
        {
            try
            {
                return a / b;
            }
            catch (DivideByZeroException)
            {
                Console.WriteLine("divide by zero");
                return 0;
            }
            finally
            {
                total++;
            }
        }

        public static List<string> Names(int count)
        {
            var list = new List<string>();
            for (int i = 0; i < count; i++)
            {
                list.Add("n" + i);
            }
            return list;
        }

        public class Nested
        {
            public double Ratio;
        }
    }

    public interface IShape { double Area(); }

    public struct Point { public int X; public int Y; }
}
