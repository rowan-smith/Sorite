//! The keywords of JSON Schema, each in a sentence.

/// What a keyword says; none for a word that no draft has.
pub fn meaning(keyword: &str) -> Option<&'static str> {
    Some(match keyword {
        "$schema" => "The draft this schema is written in. Each draft has its own keywords.",
        "$id" | "id" => "The address of this schema. References in it are read from there.",
        "$ref" => "The schema at this address holds here too.",
        "$defs" | "definitions" => {
            "Schemas to refer to. They check nothing until a `$ref` names them."
        }
        "$anchor" => "A name for this place: `#name` leads here.",
        "$dynamicRef" => {
            "Like `$ref`, but the outermost schema on the way here that has this `$dynamicAnchor` is taken."
        }
        "$dynamicAnchor" => {
            "A name that a `$dynamicRef` finds, also from a schema that extends this one."
        }
        "$recursiveRef" => "This schema again, or the outermost one that says `$recursiveAnchor`.",
        "$recursiveAnchor" => {
            "Lets a schema that extends this one take its place in `$recursiveRef`."
        }
        "$vocabulary" => {
            "Which groups of keywords a schema of schemas asks for. Sorite does not read it."
        }
        "$comment" => "A note for those who read the schema.",
        "type" => "The kind of value: one of them, or a list of those that are allowed.",
        "enum" => "The value is one of these.",
        "const" => "The value is this.",
        "properties" => {
            "A schema for each member by its name. A member that is not there is not missed."
        }
        "patternProperties" => "A schema for the members whose name fits the pattern.",
        "additionalProperties" => {
            "The members that `properties` and `patternProperties` beside it do not name. `false` allows none."
        }
        "unevaluatedProperties" => {
            "The members that nothing looked at, also not a schema that `$ref` or `allOf` brought in."
        }
        "required" => "The members that have to be there.",
        "propertyNames" => "Each name of a member fits this schema.",
        "minProperties" => "At least so many members.",
        "maxProperties" => "At most so many members.",
        "dependencies" => "What else has to hold when a member is there.",
        "dependentRequired" => "The members that have to be there when another one is.",
        "dependentSchemas" => "A schema for the whole object when a member is there.",
        "items" => {
            "The schema of the items. Beside `prefixItems`, of those after it; before Draft 2020-12 a list gave each place its own."
        }
        "prefixItems" => "A schema for the first item, the second and so on.",
        "additionalItems" => "The items after the list in `items`.",
        "unevaluatedItems" => "The items that nothing looked at.",
        "contains" => "At least one item fits this schema.",
        "minContains" => "How many items at least fit `contains`.",
        "maxContains" => "How many items at most fit `contains`.",
        "minItems" => "At least so many items.",
        "maxItems" => "At most so many items.",
        "uniqueItems" => "No two items are equal.",
        "minimum" => "The number is this or more.",
        "maximum" => "The number is this or less.",
        "exclusiveMinimum" => "The number is more than this. In Draft 4, `true` beside `minimum`.",
        "exclusiveMaximum" => "The number is less than this. In Draft 4, `true` beside `maximum`.",
        "multipleOf" => "The number is a multiple of this.",
        "minLength" => "At least so many characters.",
        "maxLength" => "At most so many characters.",
        "pattern" => {
            "The text has a part that fits this regular expression. `^` and `$` hold the ends."
        }
        "format" => "What the text stands for. A note: Sorite does not check it.",
        "allOf" => "The value fits each of these.",
        "anyOf" => "The value fits at least one of these.",
        "oneOf" => "The value fits exactly one of these.",
        "not" => "The value does not fit this.",
        "if" => "Where the value fits this, `then` holds, and else `else`.",
        "then" => "Holds where the value fits `if`.",
        "else" => "Holds where the value does not fit `if`.",
        "title" => "A short name for people.",
        "description" => "What the value is for.",
        "default" => "What is taken when there is no value. Nothing fills it in.",
        "examples" => "Values that fit, for people.",
        "deprecated" => "The value should not be used any more. It is still accepted.",
        "readOnly" => "Only whoever keeps the value sets it.",
        "writeOnly" => "The value is sent and never given back.",
        "contentEncoding" => "How bytes are written in the text, such as `base64`.",
        "contentMediaType" => "What the text holds, such as `application/json`.",
        "contentSchema" => "The schema of what the text holds. A note: it is not checked.",
        _ => return None,
    })
}
