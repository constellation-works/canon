"""A small JSON Schema checker for the plugin's own request schemas.

Python's standard library has no validator and the plugin adds no dependency. This covers
exactly the keywords the schemas under schemas/ use; an unsupported keyword raises instead of
passing silently, so a schema and this checker cannot drift apart unnoticed.
"""

import json
import os
import re

SCHEMA_DIR = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "schemas")

_ANNOTATIONS = {"$schema", "$id", "title", "description", "default", "examples"}
_SUPPORTED = _ANNOTATIONS | {
    "type", "enum", "const", "properties", "required", "additionalProperties", "items",
    "minItems", "maxItems", "minLength", "maxLength", "minimum", "maximum", "pattern",
}
_TYPES = {
    "object": lambda value: isinstance(value, dict),
    "array": lambda value: isinstance(value, list),
    "string": lambda value: isinstance(value, str),
    "integer": lambda value: isinstance(value, int) and not isinstance(value, bool),
    "number": lambda value: isinstance(value, (int, float)) and not isinstance(value, bool),
    "boolean": lambda value: isinstance(value, bool),
    "null": lambda value: value is None,
}


def load(name):
    """Load schemas/<name>.json."""
    with open(os.path.join(SCHEMA_DIR, name + ".json"), encoding="utf-8") as handle:
        return json.load(handle)


def validate(schema, value, path="$"):
    """Return a list of `path: problem` strings; empty when the value fits the schema."""
    unknown = set(schema) - _SUPPORTED
    if unknown:
        raise ValueError("unsupported schema keyword(s) at %s: %s" % (path, sorted(unknown)))
    kinds = schema.get("type")
    if kinds is not None:
        kinds = [kinds] if isinstance(kinds, str) else kinds
        if not any(_TYPES[kind](value) for kind in kinds):
            return ["%s: expected %s, got %s" % (path, "|".join(kinds), type(value).__name__)]
    problems = []
    if "enum" in schema and value not in schema["enum"]:
        problems.append("%s: %r is not one of %s" % (path, value, schema["enum"]))
    if "const" in schema and value != schema["const"]:
        problems.append("%s: expected %r" % (path, schema["const"]))
    if isinstance(value, str):
        problems += _string(schema, value, path)
    if isinstance(value, (int, float)) and not isinstance(value, bool):
        if "minimum" in schema and value < schema["minimum"]:
            problems.append("%s: below %s" % (path, schema["minimum"]))
        if "maximum" in schema and value > schema["maximum"]:
            problems.append("%s: above %s" % (path, schema["maximum"]))
    if isinstance(value, dict):
        problems += _object(schema, value, path)
    if isinstance(value, list):
        problems += _array(schema, value, path)
    return problems


def _string(schema, value, path):
    problems = []
    if len(value) < schema.get("minLength", 0):
        problems.append("%s: shorter than %d" % (path, schema["minLength"]))
    if len(value) > schema.get("maxLength", len(value)):
        problems.append("%s: longer than %d" % (path, schema["maxLength"]))
    if "pattern" in schema and not _matches(schema["pattern"], value):
        problems.append("%s: does not match %s" % (path, schema["pattern"]))
    return problems


def _matches(pattern, value):
    """Search `value` with a final `$` meaning its very end, as in JSON Schema; Python's own
    `$` also matches before a last line break."""
    if pattern.endswith("$") and not pattern.endswith("\\$"):
        pattern = pattern[:-1] + r"\Z"
    return re.search(pattern, value) is not None


def _object(schema, value, path):
    problems = []
    props = schema.get("properties", {})
    for key in schema.get("required", []):
        if key not in value:
            problems.append("%s: missing required '%s'" % (path, key))
    extra = schema.get("additionalProperties", True)
    for key, item in value.items():
        if key in props:
            problems += validate(props[key], item, "%s.%s" % (path, key))
        elif extra is False:
            problems.append("%s: unknown key '%s'" % (path, key))
        elif isinstance(extra, dict):
            problems += validate(extra, item, "%s.%s" % (path, key))
    return problems


def _array(schema, value, path):
    problems = []
    if len(value) < schema.get("minItems", 0):
        problems.append("%s: fewer than %d items" % (path, schema["minItems"]))
    if len(value) > schema.get("maxItems", len(value)):
        problems.append("%s: more than %d items" % (path, schema["maxItems"]))
    if "items" in schema:
        for index, item in enumerate(value):
            problems += validate(schema["items"], item, "%s[%d]" % (path, index))
    return problems
