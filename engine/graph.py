"""Portable schema v1 and non-evaluating parameter references."""
import json
import re

ID = re.compile(r'^[A-Za-z0-9_-]{1,80}$')


def validate(wf, types):
    errors = []
    if not isinstance(wf, dict):
        return ['Workflow must be an object']
    if wf.get('schemaVersion') != 1:
        errors.append('Only schemaVersion 1 is supported')
    if not ID.fullmatch(str(wf.get('id', ''))):
        errors.append('Invalid workflow id')
    nodes, edges = wf.get('nodes', []), wf.get('connections', [])
    if not isinstance(nodes, list) or not isinstance(edges, list):
        return errors + ['nodes and connections must be arrays']
    if not 1 <= len(nodes) <= 500 or len(edges) > 2000:
        errors.append('Require 1–500 nodes and at most 2000 connections')
    ids = set()
    for n in nodes:
        if not isinstance(n, dict):
            return errors + ['Invalid node']
        id = n.get('id')
        if not isinstance(id, str) or not ID.fullmatch(id) or id in ids:
            errors.append('Duplicate or invalid node id')
        ids.add(id)
        if n.get('type') not in types:
            errors.append('Unknown node type: ' + str(n.get('type')))
        if not isinstance(n.get('parameters', {}), dict):
            errors.append('Node parameters must be an object')
        retry = n.get('retry', {})
        if not isinstance(retry, dict) or not isinstance(retry.get('attempts', 1), int) or not 1 <= retry.get('attempts', 1) <= 10:
            errors.append('Retry attempts must be 1–10')
    incoming = {id: 0 for id in ids}
    targets = {id: [] for id in ids}
    seen = set()
    for e in edges:
        if not isinstance(e, dict) or e.get('from') not in ids or e.get('to') not in ids:
            errors.append('Connection references a missing node')
            continue
        key = (e['from'], e['to'], e.get('port', 'out'))
        if key in seen:
            errors.append('Duplicate connection')
        seen.add(key)
        if e.get('port', 'out') not in ('out', 'true', 'false'):
            errors.append('Invalid output port')
        incoming[e['to']] += 1
        targets[e['from']].append(e['to'])
    ready = [id for id in ids if incoming[id] == 0]
    count = 0
    while ready:
        id = ready.pop()
        count += 1
        for target in targets[id]:
            incoming[target] -= 1
            if incoming[target] == 0:
                ready.append(target)
    if count != len(ids):
        errors.append('Cycles are unsupported; use data.map for bounded item iteration')
    return errors


def resolve(value, context):
    if isinstance(value, dict):
        return {k: resolve(v, context) for k, v in value.items()}
    if isinstance(value, list):
        return [resolve(v, context) for v in value]
    if not isinstance(value, str):
        return value
    def lookup(path):
        result = context
        for part in path.strip().split('.'):
            if isinstance(result, list):
                result = result[int(part)]
            else:
                result = result[part]
        return result
    match = re.fullmatch(r'\{\{\s*([\w.]+)\s*\}\}', value)
    if match:
        return lookup(match[1])
    return re.sub(r'\{\{\s*([\w.]+)\s*\}\}', lambda m: str(lookup(m[1])), value)


def import_n8n(source):
    mapping = {'n8n-nodes-base.manualTrigger': 'trigger.manual', 'n8n-nodes-base.noOp': 'data.identity'}
    nodes, connections, unsupported = [], [], []
    names = {}
    for i, n in enumerate(source.get('nodes', [])):
        id = 'n' + str(i)
        names[n['name']] = id
        kind = mapping.get(n['type'])
        if not kind:
            unsupported.append({'node': n['name'], 'type': n['type'], 'reason': 'No verified semantic mapping'})
        nodes.append({'id': id, 'label': n['name'], 'type': kind or 'unsupported', 'parameters': {}, 'position': n.get('position', [100 + i * 230, 120])})
    for name, outputs in source.get('connections', {}).items():
        for port, group in enumerate(outputs.get('main', [])):
            for link in group:
                connections.append({'from': names[name], 'to': names[link['node']], 'port': 'out'})
                if port or link.get('index', 0):
                    unsupported.append({'node': name, 'reason': 'Non-default port mapping unsupported'})
    return {'workflow': {'schemaVersion': 1, 'id': 'imported', 'name': source.get('name', 'Imported'), 'nodes': nodes, 'connections': connections, 'permissions': {}}, 'unsupported': unsupported, 'executable': not unsupported}
