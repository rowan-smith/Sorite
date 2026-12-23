// Reviewed expectations for the LINQ facts of ADR 0108 stage 2.
//
// Each `//=` line describes one query of the next statement, in source
// order: its form, the source's flow and element type, then each operator
// with when it runs, and the flow and element type of its result (`-` for
// none). They were written from the documentation of the standard query
// operators and the C# specification, before any provider was run.
// A query without a line, or a line without a query, is a failure.
using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading.Tasks;
using Model;
using Seq = System.Linq.Enumerable;

namespace App;

public static class Queries
{
    public static void Methods(List<Order> orders, int[] numbers)
    {
        //= method sequence Order | Where streaming sequence Order | Select streaming sequence string
        var names = orders.Where(o => o.Total > 10).Select(o => o.Customer);
        //= method sequence Order | OrderBy buffered sequence Order | ThenBy buffered sequence Order | ToList collects sequence Order
        var sorted = orders.OrderBy(o => o.Customer).ThenBy(o => o.Id).ToList();
        //= method sequence int | Any reduces value -
        var some = numbers.Any(n => n > 3);
        //= method sequence string | Select streaming sequence int | Sum reduces value -
        var total = names.Select(int.Parse).Sum();
        //= method sequence char | Where streaming sequence char | ToArray collects sequence char
        var letters = "a1b2".Where(char.IsLetter).ToArray();
        //= method sequence Order | FirstOrDefault reduces value -
        var first = orders.FirstOrDefault();
        //= method sequence Order | GroupBy buffered sequence IGrouping<string, Order> | ToDictionary collects sequence KeyValuePair<string, int>
        //= method sequence Order | Count reduces value -
        var counts = orders.GroupBy(o => o.Customer).ToDictionary(g => g.Key, g => g.Count());
        //= method sequence Order | OfType streaming sequence RushOrder | Select streaming sequence DateTime
        var due = orders.OfType<RushOrder>().Select(r => r.Due);
        // Calls that are not LINQ: a method of List<T>, and one of string.
        var copy = orders.ToArray();
        var trimmed = "x".Trim().ToUpperInvariant();
    }

    public static void Expressions(List<Order> orders, List<object> things)
    {
        //= query sequence Order | Where streaming sequence Order | OrderBy buffered sequence Order | Select streaming sequence string
        var names = from o in orders where o.Total > 10 orderby o.Customer select o.Customer;
        //= query sequence Order | GroupBy buffered sequence IGrouping<string, Order>
        var groups = from o in orders group o by o.Customer;
        //= query sequence object | Cast streaming sequence string | Select streaming sequence int
        var lengths = from string s in things select s.Length;
        //= query sequence Order | SelectMany streaming sequence int
        var lines = from o in orders from l in o.Lines select l.Quantity;
        //= query sequence Order | Join buffered sequence string
        var pairs = from o in orders join p in orders on o.Id equals p.Id select o.Customer + p.Customer;
        // Two forms in one statement: the calls continue the expression.
        //= method sequence Order | Where streaming sequence Order | ToList collects sequence Order
        var large = (from o in orders where o.Total > 1000 select o).ToList();
    }

    public static void Providers(IQueryable<Order> db)
    {
        //= method queryable Order | Where deferred queryable Order | Select deferred queryable int
        var ids = db.Where(o => o.Total > 10).Select(o => o.Id);
        //= method queryable int | ToList collects sequence int
        var list = ids.ToList();
        //= method queryable Order | Count reduces value -
        var count = db.Count(o => o.Total > 10);
        // After AsEnumerable the rest runs in this process.
        //= method queryable Order | Where deferred queryable Order | AsEnumerable streaming sequence Order | Where streaming sequence Order
        var local = db.Where(o => o.Id > 1).AsEnumerable().Where(o => o.Customer.Length > 3);
        // The inner call is data for the provider, not a call that runs.
        //= method queryable Order | Where deferred queryable Order
        //= method sequence Line | Any reduces value - ; quoted
        var bulky = db.Where(o => o.Lines.Any(l => l.Quantity > 5));
        //= query queryable Order | OrderByDescending deferred queryable Order | Select deferred queryable string
        var best = from o in db orderby o.Total descending select o.Customer;
        //= method sequence int | AsQueryable deferred queryable int | Max reduces value -
        var max = new[] { 1, 2 }.AsQueryable().Max();
        //= method queryable Order | Large unresolved queryable Order | Take deferred queryable Order
        var some = db.Large().Take(5);
    }

    public static void Custom(List<int> values, Filter filter, Builder builder)
    {
        //= method sequence int | EveryOther deferred(iterator) sequence int | Select streaming sequence int
        var half = values.EveryOther().Select(v => v * 2);
        //= method sequence int | Where streaming sequence int | Snapshot unresolved sequence int
        var kept = values.Where(v => v > 0).Snapshot();
        // The query pattern on a type that is no sequence.
        //= query value - | Where unresolved value -
        var odd = from v in filter where v > 1 select v;
        // The same names on an unrelated type are not LINQ.
        var text = builder.Where("a").Select("b").ToList();
    }

    public static async Task Forms(List<int>? maybe, List<int> values, IAsyncEnumerable<int> stream)
    {
        //= method sequence int | Where streaming sequence int
        var direct = Seq.Where(values, v => v > 1);
        //= method sequence int | Where streaming sequence int | ToList collects sequence int
        var chained = maybe?.Where(v => v > 1)?.ToList();
        //= method sequence int | Skip streaming sequence int ; iterated
        foreach (var v in values.Skip(1))
        {
            Console.WriteLine(v);
        }
        //= method async int | Where streaming async int ; iterated
        await foreach (var v in stream.Where(v => v > 1))
        {
            Console.WriteLine(v);
        }
        //= method async int | CountAsync reduces value -
        var count = await stream.CountAsync();
        //= method sequence int | AsParallel deferred parallel int | Where deferred parallel int | ToArray collects sequence int
        var parallel = values.AsParallel().Where(v => v > 1).ToArray();
        //= method sequence int | Reverse buffered sequence int
        var range = Enumerable.Range(0, 10).Reverse();
    }

    public static void Text(List<string?> имена)
    {
        /* 😀 é */ //= method sequence string? | Where streaming sequence string? | Count reduces value -
        /* 😀 é */ var число = имена.Where(имя => имя is not null).Count();
    }
}

public sealed class Builder
{
    public Builder Where(string text) => this;
    public Builder Select(string text) => this;
    public List<string> ToList() => new();
}
