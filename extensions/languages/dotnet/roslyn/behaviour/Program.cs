using System.Collections;
using System.Reflection;
using Sorite.Roslyn;

// Every standard operator is called on a sequence that counts how often it
// is read. The table is right about an operator when
// - a deferred one reads nothing when called;
// - a streaming one gives its first result before the input is used up;
// - a buffered one has used up an input by then;
// - one that runs now has read by the time the call returns.
// An operator of the library with no case here is a failure, so a new .NET
// version cannot add one unnoticed.

const int Size = 6;
var failures = new List<string>();
var checks = 0;

Check(Operators.Enumerable, typeof(Enumerable), Cases.Enumerable, r => First((IEnumerable)r));
Check(Operators.Queryable, typeof(Queryable), Cases.Queryable, r => First((IEnumerable)r));
Check(Operators.ParallelEnumerable, typeof(ParallelEnumerable), Cases.Parallel, r => First((IEnumerable)r));
Check(Operators.AsyncEnumerable, typeof(AsyncEnumerable), Cases.Async, FirstAsync);

// Newest first, in whatever order a project names them.
string[] newest = ["net10.0-windows10.0.19041.0", "net10.0", "net8.0", "netcoreapp3.1", "netstandard2.1",
    "netstandard2.0", "net481", "net48", "net472", "net45", "net20", "other"];
for (var i = 1; i < newest.Length; i++)
{
    var rest = newest[i..];
    foreach (var given in new[] { rest, [.. rest.Reverse()] })
    {
        if (Frameworks.Newest(given) is var chosen && chosen != newest[i])
        {
            failures.Add($"the newest of {string.Join(", ", given)} is {newest[i]}, not {chosen}");
        }
    }
}
// The same version with and without a platform.
if (Frameworks.Newest(newest) != "net10.0")
{
    failures.Add("a framework with a platform was preferred to the plain one");
}

foreach (var failure in failures)
{
    Console.Error.WriteLine(failure);
}
Console.WriteLine($"{checks} operators checked on .NET {Environment.Version}, {failures.Count} failed");
return failures.Count == 0 ? 0 : 1;

void Check(string container, Type library, Dictionary<string, Func<Probe, Probe, object?>> cases, Action<object> first)
{
    var names = library.GetMethods(BindingFlags.Public | BindingFlags.Static).Select(m => m.Name).ToHashSet();
    foreach (var name in names.Except(cases.Keys).Order())
    {
        failures.Add($"{container}.{name}: no case, the table says {Operators.Execution(container, name)}");
    }
    foreach (var name in cases.Keys.Except(names).Order())
    {
        failures.Add($"{container}.{name}: the library has no such operator");
    }
    foreach (var (name, call) in cases)
    {
        checks++;
        var says = Operators.Execution(container, name);
        Probe a = new(Size), b = new(Size);
        var result = call(a, b);
        var atCall = a.Reads + b.Reads;
        void Expect(bool holds, string what)
        {
            if (!holds)
            {
                failures.Add($"{container}.{name}: the table says {says}, but {what} (read {a.Reads} and {b.Reads} of {Size})");
            }
        }
        switch (says)
        {
            case Operators.Streaming or Operators.Buffered or Operators.Deferred:
                Expect(atCall == 0, "calling it reads");
                if (says != Operators.Deferred && !Cases.Sources.Contains(name))
                {
                    first(result!);
                    var used = a.Finished || b.Finished;
                    Expect(used == (says == Operators.Buffered), used ? "it used up an input first" : "it used up no input");
                }
                break;
            case Operators.Collects or Operators.Reduces:
                Expect(atCall > 0, "calling it reads nothing");
                Expect(
                    (Result(result) is IEnumerable and not string) == (says == Operators.Collects),
                    "it returns the other kind of result");
                break;
            default:
                Expect(Cases.Unresolved.Contains(name), "nothing says why");
                break;
        }
    }
}

// What a `ValueTask<T>` holds; anything else is itself.
static object? Result(object? value) =>
    value?.GetType() is { IsGenericType: true } type && type.GetGenericTypeDefinition() == typeof(ValueTask<>)
        ? type.GetProperty("Result")!.GetValue(value)
        : value;

static void First(IEnumerable sequence)
{
    var e = sequence.GetEnumerator();
    e.MoveNext();
    (e as IDisposable)?.Dispose();
}

static void FirstAsync(object sequence)
{
    // Every probe completes synchronously. Values are boxed by the cases.
    var e = ((IAsyncEnumerable<object>)sequence).GetAsyncEnumerator();
    e.MoveNextAsync().AsTask().GetAwaiter().GetResult();
    e.DisposeAsync().AsTask().GetAwaiter().GetResult();
}

/// The numbers 1 to `size`, counting how many were read.
internal sealed class Probe(int size) : IEnumerable<int>
{
    private int reads;

    public int Reads => Volatile.Read(ref reads);

    public bool Finished { get; private set; }

    public IEnumerator<int> GetEnumerator()
    {
        for (var i = 1; i <= size; i++)
        {
            Interlocked.Increment(ref reads);
            yield return i;
        }
        Finished = true;
    }

    IEnumerator IEnumerable.GetEnumerator() => GetEnumerator();
}
