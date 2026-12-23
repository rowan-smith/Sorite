using System;
using System.Reflection;
using System.Threading;
using System.Threading.Tasks;
using Microsoft.CodeAnalysis;
using Microsoft.CodeAnalysis.Extensions;

namespace Sorite.Roslyn;

// The server finds these by interface and addresses them by class name.
// They only read: no handler changes a solution, runs project code or
// touches a file.

/// Says which contract and versions are running, before anything is asked.
public sealed class SoriteHelloHandler : IExtensionWorkspaceMessageHandler<HelloRequest, HelloReply>
{
    public Task<HelloReply> ExecuteAsync(
        HelloRequest message, ExtensionWorkspaceMessageContext context, CancellationToken cancellationToken) =>
        Task.FromResult(new HelloReply
        {
            Contract = Contract.Version,
            Extension = Version(typeof(SoriteHelloHandler).Assembly),
            Compiler = Version(typeof(Compilation).Assembly),
        });

    private static string Version(Assembly assembly)
    {
        var version = assembly.GetCustomAttribute<AssemblyInformationalVersionAttribute>()?.InformationalVersion ?? "";
        // `5.13.0-1.26514.10+commit`
        var plus = version.IndexOf('+', StringComparison.Ordinal);
        return plus < 0 ? version : version[..plus];
    }
}

/// The LINQ queries of one document.
public sealed class SoriteQueryHandler : IExtensionDocumentMessageHandler<QueryRequest, QueryReply>
{
    public async Task<QueryReply> ExecuteAsync(
        QueryRequest message, ExtensionDocumentMessageContext context, CancellationToken cancellationToken)
    {
        if (message.Contract != Contract.Version)
        {
            return new QueryReply { Error = $"contract {message.Contract} is not supported" };
        }
        if (context.TextDocument is not Document document)
        {
            return new QueryReply { Error = "not a C# document" };
        }
        return await QueryAnalysis.RunAsync(document, message, cancellationToken).ConfigureAwait(false);
    }
}
