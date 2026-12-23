using System;
using System.Collections.Generic;
using System.Linq;

namespace Model;

public static class Operators
{
    /// <summary>Its source is an iterator, so calling it runs nothing.</summary>
    public static IEnumerable<T> EveryOther<T>(this IEnumerable<T> source)
    {
        var take = true;
        foreach (var item in source)
        {
            if (take)
            {
                yield return item;
            }
            take = !take;
        }
    }

    /// <summary>Looks deferred by its type, but copies its input at once.</summary>
    public static IEnumerable<T> Snapshot<T>(this IEnumerable<T> source)
    {
        //= method sequence T | ToArray collects sequence T
        return source.ToArray();
    }

    public static IQueryable<Order> Large(this IQueryable<Order> source) =>
        //= method queryable Order | Where deferred queryable Order
        source.Where(o => o.Total > 1000);

    public static int Tally(IEnumerable<int> values)
    {
#if NETSTANDARD2_0
        //=[netstandard2.0] method sequence int | Distinct streaming sequence int | Count reduces value -
        return values.Distinct().Count();
#else
        //=[net10.0] method sequence int | Order buffered sequence int | ToList collects sequence int
        return values.Order().ToList().Count;
#endif
    }
}

/// <summary>Has the query pattern without being a sequence.</summary>
public sealed class Filter
{
    public Filter Where(Func<int, bool> keep) => this;
    public Filter Select(Func<int, int> map) => this;
}
