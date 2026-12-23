using System;
using System.Collections.Generic;
using System.Linq;

namespace Sorite.Roslyn;

/// Which target framework answers when nobody chose one.
///
/// The server's own default follows the order in which projects finished
/// loading, so it can differ between two starts. The same file must give
/// the same answer each time: the newest framework.
internal static class Frameworks
{
    public static string? Newest(IEnumerable<string> names) =>
        names.OrderByDescending(Family)
            .ThenByDescending(VersionOf)
            .ThenBy(n => n, StringComparer.Ordinal)
            .FirstOrDefault();

    /// `net10.0` before `netcoreapp3.1`, `netstandard2.0`, then the .NET
    /// Framework (`net48`, whose name has no dot) and anything else.
    private static int Family(string name) =>
        name.StartsWith("netcoreapp", StringComparison.Ordinal) ? 3
        : name.StartsWith("netstandard", StringComparison.Ordinal) ? 2
        : !name.StartsWith("net", StringComparison.Ordinal) ? 0
        : Moniker(name).Contains('.', StringComparison.Ordinal) ? 4
        : 1;

    private static Version VersionOf(string name)
    {
        var digits = Moniker(name).TrimStart("abcdefghijklmnopqrstuvwxyz".ToCharArray());
        // `net48` is 4.8 and `net472` is 4.7.2.
        if (!digits.Contains('.', StringComparison.Ordinal))
        {
            digits = string.Join('.', digits.ToCharArray()) + (digits.Length == 1 ? ".0" : "");
        }
        return Version.TryParse(digits, out var version) ? version : new Version(0, 0);
    }

    /// Without the platform: `net10.0-windows` is `net10.0`.
    private static string Moniker(string name) => name.Split('-')[0];
}
