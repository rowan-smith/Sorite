using System;
using System.Collections.Generic;
using System.Linq;
using System.Text;
using System.Threading;
using System.Threading.Tasks;
using Microsoft.CodeAnalysis;
using Microsoft.CodeAnalysis.CSharp;
using Microsoft.CodeAnalysis.CSharp.Syntax;
using Microsoft.CodeAnalysis.Operations;
using Microsoft.CodeAnalysis.Text;

namespace Sorite.Roslyn;

/// Reads the LINQ queries of a document from the compiler's operation
/// tree, which is the same for method calls and query expressions.
internal static class QueryAnalysis
{
    public static async Task<QueryReply> RunAsync(
        Document document, QueryRequest request, CancellationToken cancellationToken)
    {
        var contexts = document.GetLinkedDocumentIds()
            .Select(id => document.Project.Solution.GetDocument(id))
            .OfType<Document>()
            .Prepend(document)
            .Select(d => (Document: d, Framework: FrameworkOf(d.Project)))
            .ToList();
        var frameworks = contexts.Select(c => c.Framework).OfType<string>()
            .Distinct().Order(StringComparer.Ordinal).ToList();
        if ((request.Framework ?? Frameworks.Newest(frameworks)) is { } wanted && frameworks.Count > 0)
        {
            var match = contexts.FirstOrDefault(c => c.Framework == wanted).Document;
            if (match is null)
            {
                return new QueryReply { Error = $"the document is not compiled for {Cut(wanted)}" };
            }
            document = match;
        }
        var model = await document.GetSemanticModelAsync(cancellationToken).ConfigureAwait(false);
        var root = await document.GetSyntaxRootAsync(cancellationToken).ConfigureAwait(false);
        if (model is null || root is null)
        {
            return new QueryReply { Error = "the compiler has no model of the document" };
        }
        var text = await document.GetTextAsync(cancellationToken).ConfigureAwait(false);
        var reply = new QueryReply
        {
            Project = Cut(document.Project.AssemblyName),
            Framework = FrameworkOf(document.Project),
            Frameworks = frameworks,
            Checksum = Checksum(text),
        };
        var limit = request.MaxChains is > 0 and <= Contract.MaxChains ? request.MaxChains : Contract.MaxChains;
        new Walker(model, text, reply, limit, cancellationToken).Visit(root);
        // Only errors inside or around queries matter, but one missing
        // `using` is enough to lose an operator, so any error counts.
        reply.Incomplete = model.GetDiagnostics(null, cancellationToken)
            .Any(d => d.Severity == DiagnosticSeverity.Error);
        return reply;
    }

    /// `App (net10.0)` or `App(net10.0)`: how Roslyn names one project of
    /// several frameworks.
    private static string? FrameworkOf(Project project)
    {
        var name = project.Name;
        var open = name.LastIndexOf('(');
        return open > 0 && name.EndsWith(')') ? name[(open + 1)..^1] : null;
    }

    private static string Checksum(SourceText text)
    {
        var hash = 0xcbf29ce484222325UL;
        foreach (var b in Encoding.UTF8.GetBytes(text.ToString()))
        {
            hash = (hash ^ b) * 0x100000001b3UL;
        }
        return hash.ToString("x16", System.Globalization.CultureInfo.InvariantCulture);
    }

    private static string Cut(string text) =>
        text.Length <= Contract.MaxText ? text : string.Concat(text.AsSpan(0, Contract.MaxText - 1), "…");

    private sealed class Walker(
        SemanticModel model, SourceText text, QueryReply reply, int limit, CancellationToken cancellationToken)
    {
        private static readonly SymbolDisplayFormat Display = SymbolDisplayFormat.MinimallyQualifiedFormat
            .AddMiscellaneousOptions(SymbolDisplayMiscellaneousOptions.IncludeNullableReferenceTypeModifier);

        /// Calls already read, with the chain they belong to.
        private readonly Dictionary<SyntaxNode, Chain?> _seen = [];

        public void Visit(SyntaxNode root)
        {
            // Outermost first: a chain's last call contains the others.
            foreach (var node in root.DescendantNodes())
            {
                cancellationToken.ThrowIfCancellationRequested();
                if (node is not (InvocationExpressionSyntax or QueryExpressionSyntax) || !_seen.TryAdd(node, null))
                {
                    continue;
                }
                var operation = model.GetOperation(node, cancellationToken);
                if (operation is ITranslatedQueryOperation translated)
                {
                    operation = translated.Operation;
                }
                if (operation is null || ReadChain(node, operation) is not { } chain)
                {
                    continue;
                }
                if (reply.Chains.Count == limit)
                {
                    reply.Truncated = true;
                    break;
                }
                reply.Chains.Add(chain);
            }
            reply.Chains.Sort((a, b) => (a.Start.Line, a.Start.Character).CompareTo((b.Start.Line, b.Start.Character)));
        }

        private Chain? ReadChain(SyntaxNode node, IOperation last)
        {
            var steps = new List<Step>();
            var calls = new List<SyntaxNode>();
            var isQuery = node is QueryExpressionSyntax;
            var standard = isQuery;
            var current = last;
            while (Unwrap(current) is IInvocationOperation call && InputOf(call) is { } input)
            {
                var method = call.TargetMethod.ReducedFrom ?? call.TargetMethod;
                var container = method.ContainingType.ToDisplayString();
                var known = Operators.IsStandard(container);
                if (!known && !IsCustomOperator(method, input, isQuery && call.IsImplicit))
                {
                    break;
                }
                standard |= known;
                if (steps.Count == Contract.MaxSteps)
                {
                    reply.Truncated = true;
                    break;
                }
                steps.Add(ReadStep(call, method, container, known));
                calls.Add(call.Syntax);
                if (QueryAround(current) is { } query)
                {
                    calls.Add(query);
                }
                current = Received(input);
            }
            // Extension methods on something enumerable are not LINQ by
            // themselves: `services.AddScoped<T>()` is one.
            if (steps.Count == 0 || !standard)
            {
                return null;
            }
            steps.Reverse();
            var source = Unwrap(current);
            var chain = new Chain
            {
                Start = At(Math.Min(node.SpanStart, source.Syntax.SpanStart)),
                End = At(node.Span.End),
                Form = isQuery ? "query" : "method",
                Source = new Source
                {
                    Start = At(source.Syntax.SpanStart),
                    End = At(source.Syntax.Span.End),
                    Type = Name(source.Type),
                    Element = ElementOf(source.Type) is { } e ? Name(e) : null,
                    // A string is a sequence here, whatever it is as a result.
                    Flow = source.Type?.SpecialType == SpecialType.System_String ? "sequence" : FlowOf(source.Type),
                },
                Steps = steps,
                Iterated = IsIterated(last),
                Quoted = IsQuoted(last),
            };
            foreach (var call in calls)
            {
                // In `a?.B()?.C()` the shorter call is met first.
                if (_seen.TryGetValue(call, out var shorter) && shorter is not null)
                {
                    reply.Chains.Remove(shorter);
                }
                _seen[call] = chain;
            }
            return chain;
        }

        /// The value `?.` was applied to, for the part after it.
        private static IOperation Received(IOperation input)
        {
            if (Unwrap(input) is not IConditionalAccessInstanceOperation instance)
            {
                return input;
            }
            IOperation child = instance;
            for (var o = instance.Parent; o is not null; child = o, o = o.Parent)
            {
                if (o is IConditionalAccessOperation access && access.WhenNotNull == child)
                {
                    return access.Operation;
                }
            }
            return input;
        }

        private Step ReadStep(IInvocationOperation call, IMethodSymbol method, string container, bool known)
        {
            var (start, end) = NameSpan(call.Syntax);
            var flow = FlowOf(call.Type);
            var execution = known ? Operators.Execution(container, method.Name) : Operators.Unresolved;
            var evidence = execution == Operators.Unresolved ? "none" : "operator";
            // The one thing a custom operator's own source establishes: an
            // iterator runs nothing until its result is enumerated.
            if (!known && IsIterator(method))
            {
                (execution, evidence) = (Operators.Deferred, "iterator");
            }
            return new Step
            {
                Name = Cut(method.Name),
                Start = At(start),
                End = At(end),
                Symbol = method.OriginalDefinition.GetDocumentationCommentId() is { } id ? id : null,
                Container = Cut(container),
                Assembly = Cut(method.ContainingAssembly?.Name ?? ""),
                Type = Name(call.Type),
                Element = flow != "value" && ElementOf(call.Type) is { } e ? Name(e) : null,
                Flow = flow,
                Execution = execution,
                Evidence = evidence,
            };
        }

        /// The query expression whose last clause `operation` is.
        private static SyntaxNode? QueryAround(IOperation operation)
        {
            while (operation is IConversionOperation { IsImplicit: true } conversion)
            {
                operation = conversion.Operand;
            }
            return operation is ITranslatedQueryOperation ? operation.Syntax : null;
        }

        /// Whether the method's source, where the solution has it, yields.
        /// `IMethodSymbol.IsIterator` is only set once the body was bound.
        private bool IsIterator(IMethodSymbol method) =>
            method.OriginalDefinition.DeclaringSyntaxReferences.Any(r => r.GetSyntax(cancellationToken)
                .DescendantNodes(n => n is not (AnonymousFunctionExpressionSyntax or LocalFunctionStatementSyntax)
                    || n == r.GetSyntax(cancellationToken))
                .Any(n => n is YieldStatementSyntax));

        /// The sequence a call works on: its receiver, or the first
        /// argument of an extension method however it was called.
        private static IOperation? InputOf(IInvocationOperation call)
        {
            var method = call.TargetMethod;
            if (call.Instance is { } instance)
            {
                return instance;
            }
            return method.IsExtensionMethod && method.Parameters.Length > 0
                ? call.Arguments.FirstOrDefault(a => a.Parameter?.Ordinal == 0)?.Value
                : null;
        }

        private static bool IsCustomOperator(IMethodSymbol method, IOperation input, bool boundByQuery) =>
            boundByQuery || (method.IsExtensionMethod && FlowOf(Unwrap(input).Type) != "value");

        private static IOperation Unwrap(IOperation operation)
        {
            while (true)
            {
                switch (operation)
                {
                    case IConversionOperation { Conversion.IsUserDefined: false } conversion
                        when conversion.IsImplicit:
                        operation = conversion.Operand;
                        break;
                    case IParenthesizedOperation parenthesized:
                        operation = parenthesized.Operand;
                        break;
                    case ITranslatedQueryOperation translated:
                        operation = translated.Operation;
                        break;
                    default:
                        return operation;
                }
            }
        }

        private static bool IsIterated(IOperation operation)
        {
            var parent = operation.Parent;
            while (parent is IConversionOperation or IParenthesizedOperation or ITranslatedQueryOperation)
            {
                operation = parent;
                parent = parent.Parent;
            }
            return parent is IForEachLoopOperation loop && loop.Collection == operation;
        }

        /// Whether a lambda around the call became an expression tree.
        private static bool IsQuoted(IOperation operation)
        {
            for (var o = operation.Parent; o is not null; o = o.Parent)
            {
                if (o is IAnonymousFunctionOperation && o.Parent?.Type is INamedTypeSymbol
                    {
                        Name: "Expression", Arity: 1,
                        ContainingNamespace: { Name: "Expressions", ContainingNamespace.Name: "Linq" },
                    })
                {
                    return true;
                }
            }
            return false;
        }

        private static readonly (string Flow, string Name)[] Sequences =
        [
            ("queryable", "System.Linq.IQueryable<T>"),
            ("queryable", "System.Linq.IQueryable"),
            ("async", "System.Collections.Generic.IAsyncEnumerable<T>"),
            ("sequence", "System.Collections.Generic.IEnumerable<T>"),
            ("sequence", "System.Collections.IEnumerable"),
        ];

        private static string FlowOf(ITypeSymbol? type)
        {
            if (type is null or IErrorTypeSymbol)
            {
                return "unknown";
            }
            for (var t = type; t is not null; t = t.BaseType)
            {
                if (t.OriginalDefinition.ToDisplayString() is "System.Linq.ParallelQuery<TSource>" or "System.Linq.ParallelQuery")
                {
                    return "parallel";
                }
            }
            // A string is enumerable, but as a result it is a value.
            return type.SpecialType != SpecialType.System_String && SequenceOf(type) is { } s ? s.Flow : "value";
        }

        private static ITypeSymbol? ElementOf(ITypeSymbol? type) =>
            type is not null && SequenceOf(type)?.Type is INamedTypeSymbol { TypeArguments: [var element] }
                ? element
                : null;

        private static (string Flow, ITypeSymbol Type)? SequenceOf(ITypeSymbol type)
        {
            foreach (var (flow, name) in Sequences)
            {
                foreach (var candidate in type.AllInterfaces.Prepend(type))
                {
                    if (candidate is INamedTypeSymbol && candidate.OriginalDefinition.ToDisplayString(Full) == name)
                    {
                        return (flow, candidate);
                    }
                }
            }
            return null;
        }

        /// Interfaces are compared by full name with `T` for any argument.
        private static readonly SymbolDisplayFormat Full = SymbolDisplayFormat.CSharpErrorMessageFormat
            .WithMiscellaneousOptions(SymbolDisplayMiscellaneousOptions.None);

        private static string Name(ITypeSymbol? type) => type is null ? "" : Cut(type.ToDisplayString(Display));

        /// Where the operator is written: the method's name, or the clause
        /// of a query expression.
        private static (int Start, int End) NameSpan(SyntaxNode syntax)
        {
            var span = syntax switch
            {
                InvocationExpressionSyntax { Expression: MemberAccessExpressionSyntax m } => m.Name.Identifier.Span,
                InvocationExpressionSyntax { Expression: MemberBindingExpressionSyntax m } => m.Name.Identifier.Span,
                InvocationExpressionSyntax { Expression: SimpleNameSyntax n } => n.Identifier.Span,
                _ => syntax.Span,
            };
            return (span.Start, span.End);
        }

        private Place At(int position)
        {
            var at = text.Lines.GetLinePosition(position);
            return new Place { Line = at.Line, Character = at.Character };
        }
    }
}
