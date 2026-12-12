"""Run after cargo build. Requires jsonschema (2020-12) and referencing."""
import json
import secrets
import subprocess
import urllib.request
from pathlib import Path

from jsonschema import Draft202012Validator
from referencing import Registry, Resource


schemas = {
    path.name.split(".")[0]: json.loads(path.read_text())
    for path in Path("spec/schemas").glob("*.schema.json")
}
registry = Registry()
for schema in schemas.values():
    Draft202012Validator.check_schema(schema)
    registry = registry.with_resource(schema["$id"], Resource.from_contents(schema))


def check(name, value):
    Draft202012Validator(schemas[name], registry=registry).validate(value)
    return value


def read(path, schema="read", body=None):
    data = None if body is None else json.dumps(body).encode()
    req = urllib.request.Request(url + path, data, {"Content-Type": "application/json"})
    with urllib.request.urlopen(req, timeout=5) as response:
        result = json.load(response)
        return check(schema, result) if schema else result


def event(stream):
    line = stream.readline()
    assert line.startswith(b"data:") and stream.readline() == b"\n"
    return check("event", json.loads(line[5:]))


check("shape", json.loads(Path("examples/reader/shape.json").read_text()))
proc = subprocess.Popen(["target/debug/branchsync-demo", "127.0.0.1:0"], stdout=subprocess.PIPE)
try:
    url = proc.stdout.readline().decode().split()[-1]
    read("/read?follow=/books/B")
    op = read("/nodes/books/B/op")
    head = op["change"]["snapshot"]
    read("/read?follow=/books/B/op&hash=/books/B/op:" + head["hash"])
    read("/nodes/books/B/op?hash=" + head["hash"])
    read(f"/nodes/books/B/chapters/0/body/segments/0?instance={op['instance']}&at=1")
    with urllib.request.urlopen(url + "/stream?follow=/books/B&maxEvent=512", timeout=5) as stream:
        assert "overflow" in event(stream) and not stream.read()
    path = "/views/B/latest"
    with urllib.request.urlopen(url + f"/stream?follow={path}&window={path}:1", timeout=5) as stream:
        first = event(stream)
        check("window", first["changes"][0]["snapshot"]["node"]["v"]["text"])
        write = check("write", {"id": secrets.token_urlsafe(16), "expect": head["node"]["v"]["id"],
                                "kind": "summarize", "args": {}})
        assert read("/targets/books/B/ops", None, write)["op"] == write["id"]
        while "check" not in event(stream):
            pass
        result = read(f"/targets/books/B/ops/{write['id']}?expect={write['expect']}"
                      f"&instance={op['instance']}&at={head['at']}", "outcome")
        assert result["record"]["status"] == "completed"
    print("Reader HTTP/SSE and all nine schemas passed")
finally:
    proc.terminate()
    proc.wait()
