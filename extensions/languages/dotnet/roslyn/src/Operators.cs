using System.Collections.Frozen;
using System.Collections.Generic;

namespace Sorite.Roslyn;

/// What the documentation of the standard query operators says about when
/// they run. The compiler does not know this: it is the contract of the
/// library, checked against its behaviour by `behaviour/`.
///
/// It depends on nothing, so that check can compile the same file.
public static class Operators
{
    public const string Streaming = "streaming";
    /// Deferred, but reads all of at least one input before the first result.
    public const string Buffered = "buffered";
    /// Deferred; how it reads its input is up to the provider or scheduler.
    public const string Deferred = "deferred";
    /// Runs the query now and keeps its elements in a collection.
    public const string Collects = "collects";
    /// Runs the query now for one value.
    public const string Reduces = "reduces";
    public const string Unresolved = "unresolved";

    public const string Enumerable = "System.Linq.Enumerable";
    public const string Queryable = "System.Linq.Queryable";
    public const string AsyncEnumerable = "System.Linq.AsyncEnumerable";
    public const string ParallelEnumerable = "System.Linq.ParallelEnumerable";

    private static readonly FrozenDictionary<string, string> Known = Build();

    private static FrozenDictionary<string, string> Build()
    {
        var all = new Dictionary<string, string>();
        void Add(string execution, string names)
        {
            foreach (var name in names.Split(' '))
            {
                all.Add(name, execution);
            }
        }
        Add(Streaming, "Append AsEnumerable Cast Chunk Concat DefaultIfEmpty Distinct DistinctBy Index OfType "
            + "Prepend Select SelectMany Skip SkipLast SkipWhile Take TakeWhile Union UnionBy Where Zip "
            + "Empty InfiniteSequence Range Repeat Sequence");
        Add(Buffered, "AggregateBy CountBy Except ExceptBy GroupBy GroupJoin Intersect IntersectBy Join LeftJoin "
            + "Order OrderBy OrderByDescending OrderDescending Reverse RightJoin Shuffle TakeLast ThenBy ThenByDescending");
        Add(Collects, "ToArray ToDictionary ToHashSet ToList ToLookup");
        Add(Reduces, "Aggregate All Any Average Contains Count ElementAt ElementAtOrDefault First FirstOrDefault "
            + "Last LastOrDefault LongCount Max MaxBy Min MinBy SequenceEqual Single SingleOrDefault Sum");
        // `TryGetNonEnumeratedCount` stays unresolved: it answers at once
        // without running the query, which none of these say.
        return all.ToFrozenDictionary();
    }

    public static bool IsStandard(string container) =>
        container is Enumerable or Queryable or AsyncEnumerable or ParallelEnumerable;

    /// When the standard operator `name` of `container` runs, or
    /// `unresolved` for one this table does not know.
    public static string Execution(string container, string name)
    {
        switch (container)
        {
            case Enumerable:
                return Known.GetValueOrDefault(name, Unresolved);
            case AsyncEnumerable:
                if (name == "ToAsyncEnumerable")
                {
                    return Streaming;
                }
                // `CountAsync` and its like start when they are called.
                return name.EndsWith("Async", System.StringComparison.Ordinal)
                    ? Now(Known.GetValueOrDefault(name[..^"Async".Length], Unresolved))
                    : Later(name, Known.GetValueOrDefault(name, Unresolved));
            case Queryable:
                return name == "AsQueryable" ? Deferred : Provider(name);
            case ParallelEnumerable:
                return name switch
                {
                    "ForAll" => Reduces,
                    "AsParallel" or "AsOrdered" or "AsUnordered" or "AsSequential" or "WithCancellation"
                        or "WithDegreeOfParallelism" or "WithExecutionMode" or "WithMergeOptions" => Deferred,
                    _ => Provider(name),
                };
            default:
                return Unresolved;
        }
    }

    /// Deferred or not is known; how much is read at a time is not.
    private static string Provider(string name) =>
        Known.GetValueOrDefault(name, Unresolved) is Streaming or Buffered
            ? Deferred
            : Known.GetValueOrDefault(name, Unresolved);

    private static string Now(string execution) =>
        execution is Collects or Reduces ? execution : Unresolved;

    private static string Later(string name, string execution) =>
        execution is Streaming or Buffered ? execution : Unresolved;
}
