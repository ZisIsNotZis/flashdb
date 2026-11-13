"""Compile the bounded read slice into one normal SQLite/PostgreSQL statement.

This adapter is a functionality comparator, not a performance scoreboard. Its
explicit catalog matches the shared example fixture. It uses ordinary relational
tables and indexes, not a JSON-document implementation imposed on SQL engines.
"""
from __future__ import annotations
import json

CATALOG = {
    'Order': {'order_no': 'TEXT', 'customer_id': 'TEXT', 'status': 'TEXT'},
    'StockMovement': {'order_no': 'TEXT', 'movement_no': 'TEXT', 'sku': 'TEXT', 'loc': 'TEXT'},
    'Stock': {'sku': 'TEXT', 'loc': 'TEXT', 'on_hand': 'BIGINT'},
}


def quote(name: str) -> str:
    return '"' + name.replace('"', '""') + '"'


def literal(value: str) -> str:
    return "'" + value.replace("'", "''") + "'"


def seed(connection, data: dict, dialect: str) -> None:
    placeholder = '?' if dialect == 'sqlite' else '%s'
    with connection if dialect == 'sqlite' else connection.transaction():
        for entity, fields in CATALOG.items():
            columns = {'_handle': 'BIGINT', **fields}
            connection.execute('CREATE TABLE ' + quote(entity) + ' (' +
                               ','.join(quote(field) + ' ' + kind + (' PRIMARY KEY' if field == '_handle' else ' NOT NULL')
                                        for field, kind in columns.items()) + ')')
            sql = 'INSERT INTO ' + quote(entity) + ' (' + ','.join(map(quote, columns)) + ') VALUES (' + ','.join([placeholder] * len(columns)) + ')'
            for row in data[entity]:
                connection.execute(sql, tuple(row[field] for field in columns))
        # Normal indexes for this declared access pattern; no baseline handicap.
        connection.execute('CREATE INDEX orders_customer ON "Order" (customer_id,order_no)')
        connection.execute('CREATE INDEX movements_order ON "StockMovement" (order_no,movement_no)')
        connection.execute('CREATE INDEX stock_location ON "Stock" (sku,loc)')


def compile_request(request: dict, dialect: str, catalog=None) -> tuple[str, tuple]:
    catalog = CATALOG if catalog is None else catalog
    if dialect not in ('sqlite', 'postgres') or request.get('version') != 1:
        raise ValueError('unsupported dialect/request version')
    blocks = request['blocks']
    if not 1 <= len(blocks) <= 32:
        raise ValueError('block count outside 1..32')
    params = request.get('params', {})
    order = []
    while len(order) < len(blocks):
        ready = [key for key in sorted(blocks) if key not in order and all(dep in order for dep in blocks[key].get('needs', []))]
        if not ready:
            raise ValueError('cyclic/missing dependencies')
        order.append(ready[0])
    aliases = {key: 'fdb_r_' + str(i) for i, key in enumerate(order)}
    ctes, output, bindings = [], [], []
    placeholder = '?' if dialect == 'sqlite' else '%s'
    schema = 'main' if dialect == 'sqlite' else 'public'
    for key in order:
        block = blocks[key]
        find = block['find']
        entity = find['entity']
        fields = catalog[entity]
        projection, sort = find['select'], find['order_by']
        if not projection or not sort or len(set(projection)) != len(projection) or len(set(sort)) != len(sort):
            raise ValueError('invalid projection/order')
        if any(field not in fields for field in projection + sort):
            raise ValueError('unknown catalog field')
        if any(fields[field] in ('JSON','JSONB') for field in sort):
            raise ValueError('JSON fields cannot be ordered')
        if not 1 <= find['limit'] <= 1000:
            raise ValueError('invalid limit')
        where = []
        for field, expression in sorted(find.get('where', {}).items()):
            if field not in fields:
                raise ValueError('unknown predicate field')
            if fields[field] in ('JSON','JSONB'):
                raise ValueError('JSON fields cannot be compared')
            if set(expression) == {'param'}:
                value = params[expression['param']]
            elif set(expression) == {'value'}:
                value = expression['value']
            else:
                raise ValueError('invalid binding')
            if value is None:
                where.append('d.' + quote('_handle' if field == '_ref' else field) + ' IS NULL')
            else:
                if not isinstance(value, (str, int, bool)):
                    raise ValueError('unsupported scalar')
                where.append('d.' + quote('_handle' if field == '_ref' else field) + '=' + placeholder)
                bindings.append(value)
        if join := find.get('join'):
            if join['from'] not in block.get('needs', []) or not 1 <= len(join['on']) <= 8:
                raise ValueError('invalid join dependency')
            parent = blocks[join['from']]['find']
            left, right = [], []
            for child, source in sorted(join['on'].items()):
                if child not in fields or source not in parent['select']:
                    raise ValueError('invalid join fields')
                left.append('d.' + quote('_handle' if child == '_ref' else child))
                right.append('p.' + quote(source))
            # Row-value IN preserves one-parent-row composite association and
            # NULL exclusion without multiplying children. It also lets ordinary
            # SQLite indexes search the child keys: correlated EXISTS scanned
            # the whole child table in the measured direct-API probe.
            where.append('(' + ','.join(left) + ') IN (SELECT ' + ','.join(right) +
                         ' FROM ' + quote(aliases[join['from']]) + ' p)')
        if expression := find.get('after'):
            if set(expression)=={'param'}:
                cursor=params[expression['param']]
            elif set(expression)=={'value'}:
                cursor=expression['value']
            else:
                raise ValueError('invalid cursor binding')
            if cursor is not None:
                if (not isinstance(cursor,dict) or set(cursor)!={'values','reference'}
                        or not isinstance(cursor['values'],list) or len(cursor['values'])!=len(sort)
                        or type(cursor['reference']) is not int or cursor['reference']<=0):
                    raise ValueError('invalid page cursor')
                # Null-first lexicographic order, then stable logical identity.
                alternatives=[]
                for position in range(len(sort)+1):
                    terms=[]
                    for field,value in zip(sort[:position],cursor['values'][:position]):
                        column='d.'+quote('_handle' if field=='_ref' else field)
                        if value is None: terms.append(column+' IS NULL')
                        else: terms.append(column+'='+placeholder);bindings.append(value)
                    if position==len(sort):
                        terms.append('d._handle>'+placeholder);bindings.append(cursor['reference'])
                    else:
                        field,value=sort[position],cursor['values'][position]
                        column='d.'+quote('_handle' if field=='_ref' else field)
                        if value is None: terms.append(column+' IS NOT NULL')
                        elif isinstance(value,(str,int,bool)):
                            terms.append(column+'>'+placeholder);bindings.append(value)
                        else: raise ValueError('unsupported cursor scalar')
                    alternatives.append('('+' AND '.join(terms)+')')
                where.append('('+' OR '.join(alternatives)+')')
        ordering = ','.join('d.' + quote('_handle' if field == '_ref' else field) + ' ASC NULLS FIRST' for field in sort) + ',d._handle'
        columns = ','.join('d.' + quote('_handle' if field == '_ref' else field) + ' AS ' + quote(field) for field in projection)
        ordinal = '__fdb_ordinal'
        while ordinal in fields:
            ordinal = '_' + ordinal
        body = 'SELECT ' + columns + ',row_number() OVER (ORDER BY ' + ordering + ') AS ' + quote(ordinal) + ' FROM ' + schema + '.' + quote(entity) + ' d'
        if where:
            body += ' WHERE ' + ' AND '.join(where)
        body += ' ORDER BY ' + ordering + ' LIMIT ' + str(find['limit'])
        ctes.append(quote(aliases[key]) + ' AS (' + body + ')')
        constructor = 'json_object' if dialect == 'sqlite' else 'json_build_object'
        values = []
        for field in projection:
            value = quote(field)
            if dialect == 'sqlite' and fields[field] in ('JSON','JSONB'):
                value = 'json(' + value + ')'
            elif dialect == 'sqlite' and fields[field] == 'BOOLEAN':
                value = 'CASE WHEN ' + value + ' IS NULL THEN NULL ELSE json(CASE WHEN ' + value + " THEN 'true' ELSE 'false' END) END"
            values.append(literal(field) + ',' + value)
        output.append('SELECT ' + literal(key) + ' AS block,' + quote(ordinal) + ' AS ordinal,' + constructor + '(' + ','.join(values) + ') AS row FROM ' + quote(aliases[key]))
    return 'WITH ' + ','.join(ctes) + ' ' + ' UNION ALL '.join(output) + ' ORDER BY block,ordinal', tuple(bindings)


def execute(connection, request: dict, dialect: str, catalog=None) -> dict:
    sql, params = compile_request(request, dialect, catalog)
    result = {key: [] for key in sorted(request['blocks'])}
    for block, _, row in connection.execute(sql, params).fetchall():
        result[block].append(json.loads(row) if isinstance(row, str) else row)
    return result
