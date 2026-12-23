using System.Collections.Generic;
using System.Text.Json.Serialization;

namespace Sorite.Roslyn;

// The messages between Sorite's core and this assembly, as JSON. The core
// refuses an answer whose contract number it does not know, so any change
// to a field's meaning needs a new number.

public static class Contract
{
    public const int Version = 1;

    /// Hard limits; a request may ask for less, never for more.
    public const int MaxChains = 500;
    public const int MaxSteps = 100;
    public const int MaxText = 300;
}

public sealed class HelloRequest
{
    [JsonPropertyName("contract")] public int Contract { get; set; }
}

public sealed class HelloReply
{
    [JsonPropertyName("contract")] public int Contract { get; set; }
    [JsonPropertyName("extension")] public string Extension { get; set; } = "";
    /// The version of the Roslyn that loaded this assembly.
    [JsonPropertyName("compiler")] public string Compiler { get; set; } = "";
}

public sealed class QueryRequest
{
    [JsonPropertyName("contract")] public int Contract { get; set; }
    /// The target framework to answer for; null for the document's default.
    [JsonPropertyName("framework")] public string? Framework { get; set; }
    [JsonPropertyName("maxChains")] public int MaxChains { get; set; }
}

public sealed class QueryReply
{
    [JsonPropertyName("contract")] public int Contract { get; set; } = Roslyn.Contract.Version;
    /// Why there is no answer; the other fields then say nothing.
    [JsonPropertyName("error")] public string? Error { get; set; }
    [JsonPropertyName("project")] public string Project { get; set; } = "";
    [JsonPropertyName("framework")] public string? Framework { get; set; }
    /// Every framework the document is compiled for.
    [JsonPropertyName("frameworks")] public List<string> Frameworks { get; set; } = [];
    /// FNV-1a (64 bits, hexadecimal) of the analysed text as UTF-8.
    [JsonPropertyName("checksum")] public string Checksum { get; set; } = "";
    /// The document does not compile: some operators may be missing.
    [JsonPropertyName("incomplete")] public bool Incomplete { get; set; }
    [JsonPropertyName("truncated")] public bool Truncated { get; set; }
    [JsonPropertyName("chains")] public List<Chain> Chains { get; set; } = [];
}

public sealed class Place
{
    [JsonPropertyName("line")] public int Line { get; set; }
    /// UTF-16 code units, as in LSP.
    [JsonPropertyName("character")] public int Character { get; set; }
}

public sealed class Chain
{
    [JsonPropertyName("start")] public Place Start { get; set; } = new();
    [JsonPropertyName("end")] public Place End { get; set; } = new();
    /// `method` or `query` (query expression syntax).
    [JsonPropertyName("form")] public string Form { get; set; } = "method";
    [JsonPropertyName("source")] public Source Source { get; set; } = new();
    [JsonPropertyName("steps")] public List<Step> Steps { get; set; } = [];
    /// Iterated by a `foreach` at this place.
    [JsonPropertyName("iterated")] public bool Iterated { get; set; }
    /// Part of an expression tree handed to a query provider: it does not
    /// run as written.
    [JsonPropertyName("quoted")] public bool Quoted { get; set; }
}

public sealed class Source
{
    [JsonPropertyName("start")] public Place Start { get; set; } = new();
    [JsonPropertyName("end")] public Place End { get; set; } = new();
    [JsonPropertyName("type")] public string Type { get; set; } = "";
    [JsonPropertyName("element")] public string? Element { get; set; }
    [JsonPropertyName("flow")] public string Flow { get; set; } = "unknown";
}

public sealed class Step
{
    [JsonPropertyName("name")] public string Name { get; set; } = "";
    [JsonPropertyName("start")] public Place Start { get; set; } = new();
    [JsonPropertyName("end")] public Place End { get; set; } = new();
    /// The documentation comment id of the method the compiler bound, or
    /// null when it bound none.
    [JsonPropertyName("symbol")] public string? Symbol { get; set; }
    /// The type that declares the method, with its namespace.
    [JsonPropertyName("container")] public string Container { get; set; } = "";
    [JsonPropertyName("assembly")] public string Assembly { get; set; } = "";
    [JsonPropertyName("type")] public string Type { get; set; } = "";
    [JsonPropertyName("element")] public string? Element { get; set; }
    [JsonPropertyName("flow")] public string Flow { get; set; } = "unknown";
    [JsonPropertyName("execution")] public string Execution { get; set; } = "unresolved";
    /// What establishes `execution`: `operator` (the documented contract
    /// of a standard operator), `iterator` (the method's own source is an
    /// iterator) or `none`.
    [JsonPropertyName("evidence")] public string Evidence { get; set; } = "none";
}
