"""XY transforms and outline bounds for placed cad2d-ir geometry."""

import math

IDENTITY = (1, 0, 0, 1, 0, 0)


def transform_point(matrix, x, y):
    a, b, c, d, e, f = matrix
    return [a * x + c * y + e, b * x + d * y + f]


def insert_matrix(entity, block):
    if "transform" in entity:
        return entity["transform"]
    scale = entity.get("scale", 1)
    sx, sy = scale if isinstance(scale, list) else (scale, scale)
    angle = math.radians(entity.get("rotation", 0))
    cos, sin = math.cos(angle), math.sin(angle)
    a, b, c, d = sx * cos, sx * sin, -sy * sin, sy * cos
    bx, by = block.get("base_point", [0, 0])
    x, y = entity["insert"]
    return [a, b, c, d, x - a * bx - c * by, y - b * bx - d * by]


def compose(parent, child):
    a, b, c, d, _, _ = parent
    u, v, w, z, x, y = child
    return [
        a * u + c * v,
        b * u + d * v,
        a * w + c * z,
        b * w + d * z,
        *transform_point(parent, x, y),
    ]


def outline_bounds(entity, matrix):
    """Exact bounds of the supported IR paths, in the containing drawing space."""
    kind = entity["kind"]
    if kind == "LINE":
        points = [entity["p1"], entity["p2"]]
    elif kind == "LWPOLYLINE" and all(
        len(p) == 2 or p[2] == 0 for p in entity["vertices"]
    ):
        points = entity["vertices"]
    elif kind in ("CIRCLE", "ARC"):
        x, y = entity["center"]
        radius = entity["radius"]
        a, b, c, d, _, _ = matrix
        # Extrema on each transformed axis occur at these parameters and their opposites.
        angles = [math.atan2(c, a), math.atan2(d, b)]
        angles += [angle + math.pi for angle in angles]
        if kind == "ARC":
            start, end = map(math.radians, (entity["start_angle"], entity["end_angle"]))
            if not entity.get("ccw", True):
                start, end = end, start
            if abs(end - start) < math.tau:
                sweep = (end - start) % math.tau
                angles = [t for t in angles if (t - start) % math.tau <= sweep]
            angles.extend((start, end))
        points = [(x + radius * math.cos(t), y + radius * math.sin(t)) for t in angles]
    else:
        return None
    xs, ys = zip(*(transform_point(matrix, p[0], p[1]) for p in points))
    return [[min(xs), min(ys)], [max(xs), max(ys)]]


def union_bounds(bounds, extra):
    if bounds is None:
        return extra
    return [
        [min(bounds[0][i], extra[0][i]) for i in (0, 1)],
        [max(bounds[1][i], extra[1][i]) for i in (0, 1)],
    ]
