"""Validate the checked-out sources, exported retrieval index, and staged topology graphs."""

import argparse
import json
import re
import subprocess
from pathlib import Path, PurePosixPath


PATH_FIELDS = {
    "code": "file_path", "readme": "file_path", "module_doc": "file_path",
    "file": "file_path", "crate": "crate_path", "folder": "folder_path", "cluster": "path",
}


def git_paths(checkout):
    entries = subprocess.check_output(["git", "-C", checkout, "ls-tree", "-rtz", "HEAD"])
    files, directories = set(), {""}
    for entry in entries.split(b"\0"):
        if entry:
            metadata, path = entry.split(b"\t", 1)
            target = directories if metadata.split()[1] == b"tree" else files
            target.add(path.decode("utf-8"))
    return files, directories


def source_revision(checkout):
    """Record the tree that produced the evidence, including umbrella projects."""
    remote = subprocess.check_output(
        ["git", "-C", checkout, "config", "--get", "remote.origin.url"], text=True
    ).strip().removesuffix(".git")
    match = re.fullmatch(r"https://github\.com/([\w.-]+/[\w.-]+)", remote, re.ASCII)
    if not match:
        raise ValueError(f"Expected a public GitHub HTTPS clone in {checkout}")
    commit = subprocess.check_output(["git", "-C", checkout, "rev-parse", "HEAD"], text=True).strip()
    return {"repository": match[1], "commit": commit}


def verify(index, graphs, checkouts):
    projects = set(index["projects"])
    standalone = set(checkouts) - {"portfolio"}
    if missing := standalone - projects:
        raise ValueError(f"Configured projects missing from index: {sorted(missing)}")
    if purged := projects.intersection({"portfolio", "certificates"}):
        raise ValueError(f"Purged projects present: {sorted(purged)}")

    # Named repositories are ingested individually. Umbrella paths retain the
    # top-level project directory because their ingest root is portfolio/.
    anchors, code_projects = {}, {}
    count = 0
    for kind, field in PATH_FIELDS.items():
        for chunk in index[f"{kind}_chunks"]:
            project, path, chunk_id = chunk["project_name"], chunk[field], chunk["chunk_id"]
            if project not in projects:
                raise ValueError(f"{kind} {chunk_id} has unknown project {project!r}")
            repo = project if project in standalone else "portfolio"
            files, dirs = checkouts[repo]
            expected = dirs if kind in {"crate", "folder", "cluster"} else files
            if path not in expected or (repo == "portfolio" and PurePosixPath(path).parts[:1] != (project,)):
                raise ValueError(f"{project}: {kind} path {path!r} does not match its checkout")
            if kind in {"code", "file"}:
                anchors[project, kind, chunk_id] = path
            if kind == "code":
                code_projects.setdefault(chunk_id, set()).add(project)
            count += 1

    nodes = edges = 0
    for project in projects:
        graph = graphs.get(project)
        if graph is None:
            if any(key[0] == project for key in anchors):
                raise ValueError(f"No staged topology for {project}")
            continue
        ids = set()
        for node in graph["nodes"]:
            if anchors.get((project, node["kind"], node["id"])) != node["file"]:
                raise ValueError(f"{project}: graph {node['kind']} {node['file']!r} has no matching retrieval source")
            ids.add(node["id"])
        for edge in graph["edges"]:
            if edge["source"] not in ids or edge["target"] not in ids:
                raise ValueError(f"{project}: topology edge references a missing node")
        nodes += len(graph["nodes"])
        edges += len(graph["edges"])
    for edge in index.get("call_edges", []):
        callers = code_projects.get(edge["caller"], set())
        callees = code_projects.get(edge["callee"], set())
        if not callers.intersection(callees):
            raise ValueError(f"Call edge has no two code endpoints in the same project: {edge}")
    return f"{len(projects)} projects, {count} chunks, {nodes} graph nodes, {edges} graph edges, {len(index.get('call_edges', []))} call edges"


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("static_dir", type=Path)
    cli.add_argument("checkout_dir", type=Path)
    args = cli.parse_args()
    names = [item["name"] for item in json.loads(Path("config/targets.json").read_bytes())]
    checkouts = {name: git_paths(args.checkout_dir / name) for name in [*names, "portfolio"]}
    index = json.loads((args.static_dir / "index.json").read_bytes())
    graphs = {}
    for artifact in (args.static_dir / "viz").glob("graph_viz_*.json"):
        graph = json.loads(artifact.read_bytes())
        project = graph["project"]
        # Keep in sync with the ingest and browser sanitize_project filename rule.
        filename = "".join(c if c.isascii() and (c.isalnum() or c in ".-_") else "_" for c in project)
        if project not in index["projects"] or project in graphs or artifact.stem != f"graph_viz_{filename}":
            raise ValueError(f"Unexpected or duplicate graph artifact: {artifact}")
        graphs[project] = graph
    print(verify(index, graphs, checkouts))
    revisions = {repo: source_revision(args.checkout_dir / repo) for repo in checkouts}
    sources = {
        project: revisions[project if project in names else "portfolio"]
        for project in index["projects"]
    }
    (args.static_dir / "source-revisions.json").write_text(
        json.dumps(sources, indent=2, sort_keys=True) + "\n", encoding="utf-8"
    )
