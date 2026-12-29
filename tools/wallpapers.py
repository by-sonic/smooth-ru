"""The wallpapers of Smooth RU, made in Blender. Everything in them is built here: no models, no photographs, nothing of anybody else.

    blender -b --factory-startup -P tools/wallpapers.py -- lake day 3840 192 lake-day.png

Scenes: silk, ribbons, bloom, pearls, dunes, lake; each by `day` and by `night`. `tools/finish.py` makes what the program needs out of them.
"""
import bpy, sys, math, numpy as np
from mathutils import Vector
a = sys.argv[sys.argv.index("--") + 1:]
SCENE, DARK, W, SAMPLES, OUT = a[0], a[1] == "night", int(a[2]), int(a[3]), a[4]
H = W * 9 // 16
bpy.ops.wm.read_factory_settings(use_empty=True)
sc = bpy.context.scene
sc.render.engine = "CYCLES"
pr = bpy.context.preferences.addons["cycles"].preferences
for kind in ("OPTIX", "CUDA"):
    try:
        pr.compute_device_type = kind; pr.get_devices()
        if any(d.type == kind for d in pr.devices): break
    except Exception as e: print("device", e)
for d in pr.devices: d.use = d.type != "CPU"
cy = sc.cycles
cy.device = "GPU"; cy.samples = SAMPLES; cy.use_adaptive_sampling = True; cy.adaptive_threshold = 0.01
cy.use_denoising = True; cy.denoiser = "OPENIMAGEDENOISE"
cy.max_bounces = 16; cy.transmission_bounces = 14; cy.transparent_max_bounces = 16; cy.caustics_refractive = False; cy.caustics_reflective = False
cy.sample_clamp_indirect = 6
sc.render.resolution_x, sc.render.resolution_y, sc.render.resolution_percentage = W, H, 100
sc.render.image_settings.file_format = "PNG"; sc.render.image_settings.color_depth = "16"
def view(name, look="None", exposure=0.0, gamma=1.0):
    vs = sc.view_settings
    vs.view_transform = name
    try: vs.look = look
    except Exception as e: print("look", e, [x.identifier for x in vs.bl_rna.properties["look"].enum_items])
    vs.exposure, vs.gamma = exposure, gamma

def rgb(h):
    c = [((h >> s) & 255) / 255 for s in (16, 8, 0)]
    return tuple(v / 12.92 if v <= 0.04045 else ((v + 0.055) / 1.055) ** 2.4 for v in c) + (1.0,)

def grid(name, P, mat, thick=0.0, bevel=0.0):
    """A surface out of points of the shape (rows, columns, 3); u runs along the columns, v along the rows."""
    n, m = P.shape[:2]
    me = bpy.data.meshes.new(name)
    i = np.arange(n * m).reshape(n, m)
    q = np.stack([i[:-1, :-1], i[:-1, 1:], i[1:, 1:], i[1:, :-1]], -1).reshape(-1, 4)
    me.vertices.add(n * m); me.vertices.foreach_set("co", P.astype("f4").ravel())
    me.loops.add(q.size); me.loops.foreach_set("vertex_index", q.astype("i4").ravel())
    me.polygons.add(len(q)); me.polygons.foreach_set("loop_start", np.arange(0, q.size, 4, dtype="i4"))
    uv = me.uv_layers.new(name="UVMap")
    g = np.stack(np.meshgrid(np.linspace(0, 1, m), np.linspace(0, 1, n)), -1).reshape(-1, 2)
    uv.data.foreach_set("uv", g[q.ravel()].astype("f4").ravel())
    me.polygons.foreach_set("use_smooth", np.ones(len(q), bool))
    me.update(calc_edges=True); me.validate()
    o = bpy.data.objects.new(name, me); sc.collection.objects.link(o); me.materials.append(mat)
    if thick:
        s = o.modifiers.new("thick", "SOLIDIFY"); s.thickness = thick; s.offset = 0; s.use_even_offset = True
    if bevel:
        b = o.modifiers.new("round", "BEVEL"); b.width = bevel; b.segments = 4; b.limit_method = "ANGLE"; b.angle_limit = math.radians(50)
    return o

class Nodes:
    def __init__(self, name):
        self.m = bpy.data.materials.new(name); self.m.use_nodes = True
        self.t = self.m.node_tree
        self.b = next(n for n in self.t.nodes if n.type == "BSDF_PRINCIPLED")
    def new(self, kind, **k):
        n = self.t.nodes.new(kind)
        for key, v in k.items(): setattr(n, key, v)
        return n
    def link(self, a, b): self.t.links.new(a, b)
    def put(self, **k):
        for key, v in k.items():
            key = key.replace("_", " ")
            if key not in self.b.inputs: print("no input", key, [i.name for i in self.b.inputs]); continue
            self.b.inputs[key].default_value = v
    def ramp(self, fac, stops, smooth=True):
        r = self.new("ShaderNodeValToRGB"); e = r.color_ramp
        e.interpolation = "EASE" if smooth else "LINEAR"
        while len(e.elements) > 1: e.elements.remove(e.elements[-1])
        e.elements[0].position, e.elements[0].color = stops[0][0], rgb(stops[0][1])
        for p, c in stops[1:]:
            x = e.elements.new(p); x.color = rgb(c)
        self.link(fac, r.inputs[0]); return r.outputs[0]
    def uv(self):
        t = self.new("ShaderNodeTexCoord"); s = self.new("ShaderNodeSeparateXYZ"); self.link(t.outputs["UV"], s.inputs[0]); return s.outputs[0], s.outputs[1]
    def math(self, op, a, b=0.0, c=0.0):
        n = self.new("ShaderNodeMath", operation=op)
        for i, v in enumerate((a, b, c)):
            if i < len(n.inputs):
                if hasattr(v, "links") or isinstance(v, bpy.types.NodeSocket): self.link(v, n.inputs[i])
                else: n.inputs[i].default_value = v
        return n.outputs[0]
    def mix(self, fac, a, b):
        n = self.new("ShaderNodeMix", data_type="RGBA")
        if isinstance(fac, bpy.types.NodeSocket): self.link(fac, n.inputs[0])
        else: n.inputs[0].default_value = fac
        for v, i in ((a, 6), (b, 7)):
            if isinstance(v, bpy.types.NodeSocket): self.link(v, n.inputs[i])
            else: n.inputs[i].default_value = v
        return n.outputs[2]

def aim(o, at): o.rotation_euler = (Vector(at) - o.location).to_track_quat("-Z", "Y").to_euler()
def camera(at, to, lens=50, fstop=None, focus=None):
    c = bpy.data.cameras.new("cam"); o = bpy.data.objects.new("cam", c); sc.collection.objects.link(o)
    o.location = at; aim(o, to); c.lens = lens; c.clip_end = 1000; sc.camera = o
    if fstop:
        c.dof.use_dof = True; c.dof.aperture_fstop = fstop; c.dof.focus_distance = focus or (Vector(at) - Vector(to)).length
    return o
def area(at, to, size, power, col, size_y=None):
    l = bpy.data.lights.new("area", "AREA"); l.energy = power; l.color = rgb(col)[:3]; l.size = size
    l.shape = "RECTANGLE" if size_y else "DISK"
    if size_y: l.size_y = size_y
    o = bpy.data.objects.new("area", l); sc.collection.objects.link(o); o.location = at; aim(o, to); return o
def world(col, strength):
    w = bpy.data.worlds.new("w"); sc.world = w; w.use_nodes = True
    b = next(n for n in w.node_tree.nodes if n.type == "BACKGROUND"); b.inputs[0].default_value = rgb(col); b.inputs[1].default_value = strength
    return w

def noise2(x, y, seed):
    """Smooth random hills, -1 to 1."""
    rs = np.random.RandomState(seed); g = rs.uniform(-1, 1, (256, 256))
    xi, yi = np.floor(x).astype(int), np.floor(y).astype(int); u, v = x - xi, y - yi
    u = u ** 3 * (u * (u * 6 - 15) + 10); v = v ** 3 * (v * (v * 6 - 15) + 10)
    f = lambda a, b: g[(yi + b) % 256, (xi + a) % 256]
    return (f(0, 0) * (1 - u) + f(1, 0) * u) * (1 - v) + (f(0, 1) * (1 - u) + f(1, 1) * u) * v
def fbm(x, y, seed, octaves=4, gain=0.5):
    out, a = 0, 1.0
    for o in range(octaves):
        out = out + a * noise2(x * 2 ** o, y * 2 ** o, seed + o); a *= gain
    return out

def silk():
    """Sheets of satin in waves, one over the other. Seen from above."""
    day = [(0xa9dcff, 0xffe9c9), (0x5bb4ff, 0xffb999), (0x2f86ff, 0xff7f86), (0x3a5cf8, 0xff4d8a), (0x4a3ae6, 0xf0378c), (0x3f22c0, 0xb82c98), (0x2a178f, 0x7a2394)]
    night = [(0x0d1740, 0x2c1a52), (0x10286e, 0x521f6c), (0x133aa8, 0x7e2272), (0x2238d0, 0xb42270), (0x3122b4, 0xa01c6c), (0x241486, 0x6e185e), (0x160e58, 0x40124a)]
    x = np.linspace(-10, 10, 1200)
    t = np.linspace(0, 1, 800)
    for k, (c0, c1) in enumerate(night if DARK else day):
        f = k
        edge = 4.75 - f * 1.36 + 0.95 * np.sin(x * 0.34 + f * 0.95) + 0.24 * np.sin(x * 0.80 + f * 1.6) - x * 0.36
        s = (t ** 1.7 * 7.5)[:, None]
        X = np.broadcast_to(x, (len(t), len(x)))
        r = 0.22
        # A quarter of a circle that runs out into the slope without a kink.
        ang = np.minimum(s / r, math.pi / 2); flat = np.maximum(s - r * math.pi / 2, 0)
        y = r * np.cos(ang) - r - flat
        z = r * np.sin(ang)
        soft = 1 - np.exp(-(flat / 0.55) ** 2)
        folds = 0.62 * np.exp(-((flat - 0.9) / 1.2) ** 2) * soft + 0.24 * np.sin(flat * 2.0 + X * 0.40 + f * 1.7) * soft + 0.10 * np.sin(flat * 1.1 - X * 0.75 + f) * soft
        P = np.stack([X, edge[None, :] + y, f * 1.05 + z + folds], -1)
        n = Nodes(f"silk{k}")
        u, v = n.uv()
        col = n.ramp(n.math("ADD", u, n.math("MULTIPLY", v, 0.20)), [(0.16, c0), (0.92, c1)])
        n.link(col, n.b.inputs["Base Color"])
        # Threads, too fine to be seen one by one: they only make the light run along the folds.
        n.put(Roughness=0.36, Anisotropic=0.45, Sheen_Weight=0.35, Sheen_Roughness=0.3, Coat_Weight=0.18, Coat_Roughness=0.25, Subsurface_Weight=0.10, Subsurface_Scale=0.3)
        n.b.inputs["Sheen Tint"].default_value = rgb(c1)
        grid(f"silk{k}", P, n.m)
    camera((0, -1.2, 27), (0, -0.25, 2), lens=66)
    if DARK:
        world(0x1c2560, 0.35)
        area((-9, 10, 7), (0, 0, 1), 6, 1500, 0x9db4ff); area((10, -7, 6), (1, 0, 1), 5, 900, 0xff8fb0); area((0, 2, 14), (0, 0, 0), 12, 320, 0xb0b8ff)
        view("Khronos PBR Neutral", "None", 1.15)
    else:
        world(0xe6eeff, 0.85)
        area((-9, 10, 8), (0, 0, 1), 5, 2700, 0xfff3e4); area((10, -8, 7), (1, 0, 1), 6, 1100, 0xffc9d8); area((0, 2, 15), (0, 0, 0), 14, 700, 0xffffff)
        view("Khronos PBR Neutral", "None", 0.30)

def ribbons():
    """Broad ribbons of milky glass, turning as they go."""
    n = Nodes("back"); u, v = n.uv()
    stops = [(0.0, 0x04081f), (0.45, 0x0c1a55), (0.8, 0x3b1766), (1.0, 0x7a1f5c)] if DARK else [(0.0, 0x5aa9ff), (0.4, 0xb7dcff), (0.7, 0xffe3dc), (1.0, 0xffb59a)]
    c = n.ramp(n.math("ADD", n.math("MULTIPLY", u, 0.7), n.math("MULTIPLY", v, 0.3)), stops)
    em = n.new("ShaderNodeEmission"); n.link(c, em.inputs[0]); em.inputs[1].default_value = 0.8 if DARK else 0.95
    n.link(em.outputs[0], next(x for x in n.t.nodes if x.type == "OUTPUT_MATERIAL").inputs["Surface"])
    gx, gz = np.meshgrid(np.linspace(-14, 14, 3), np.linspace(-8, 8, 3)); grid("back", np.stack([gx, np.full_like(gx, 7.0), gz], -1), n.m)
    pal = [(0x2f7bff, 0x7a5cff), (0x18b8f0, 0x2f7bff), (0x7a5cff, 0xff5fa0), (0xff6f9c, 0xffa262), (0x2f7bff, 0x18d0e0)] if DARK else [(0x2b7bff, 0x8a6bff), (0x22c0f5, 0x3b86ff), (0x8a6bff, 0xff6fae), (0xff7fa6, 0xffb06a), (0x3b86ff, 0x35d6e6)]
    t = np.linspace(0, 1, 1100); w = np.linspace(-1, 1, 120)
    for k in range(5):
        x = -13 + 26 * t
        z = (2.6 - k * 1.25) + 1.35 * np.sin(x * 0.27 + k * 0.85) + 0.30 * np.sin(x * 0.61 + k * 1.9)
        y = -1.6 + k * 0.95 + 0.8 * np.sin(x * 0.24 + k * 1.4)
        roll = 0.35 + 0.85 * np.sin(x * 0.19 + k * 1.25)
        half = 1.35 + 0.35 * np.sin(x * 0.21 + k * 2.2)
        c = np.stack([x, y, z], -1); d = np.gradient(c, axis=0); d /= np.linalg.norm(d, axis=1, keepdims=True)
        side = np.cross(d, np.array([0, 1.0, 0])); side /= np.linalg.norm(side, axis=1, keepdims=True); nor = np.cross(side, d)
        q = side * np.cos(roll)[:, None] + nor * np.sin(roll)[:, None]; bend = np.cross(d, q)
        # The cut across it is a flat drop: thick in the middle, round at its edges.
        up = np.concatenate([w, w[::-1][1:-1]]); sign = np.concatenate([np.ones(len(w)), -np.ones(len(w) - 2)])
        th = 0.17 * (1 - np.abs(up) ** 6) ** 0.5 * sign
        up = np.append(up, up[0]); th = np.append(th, th[0])
        P = c[:, None] + q[:, None] * (up[None, :, None] * half[:, None, None]) + bend[:, None] * ((up[None, :, None] ** 2) * 0.42 * half[:, None, None] + th[None, :, None])
        m = Nodes(f"glass{k}"); mu, mv = m.uv()
        col = m.ramp(mv, [(0.2, pal[k][0]), (0.8, pal[k][1])])
        m.link(m.mix(0.62, col, (1, 1, 1, 1)), m.b.inputs["Base Color"])
        m.put(Roughness=0.16, IOR=1.22, Transmission_Weight=0.93, Coat_Weight=1.0, Coat_Roughness=0.03, Coat_IOR=1.5, Thin_Film_Thickness=420.0, Thin_Film_IOR=1.33)
        m.link(col, m.b.inputs["Emission Color"]); m.put(Emission_Strength=0.10 if DARK else 0.14)
        grid(f"glass{k}", P, m.m)
    camera((0, -19, 0.6), (0, 0, 0.1), lens=60, fstop=1.4, focus=18.6)
    if DARK:
        world(0x1a2a70, 0.35)
        area((-10, -6, 9), (0, 0, 0), 5, 1900, 0xbcd2ff); area((11, -4, -6), (0, 0, 0), 4, 1500, 0xff8fbe); area((0, 4, 9), (0, 0, 0), 10, 1400, 0x8f9dff, 2.0); area((3, -12, 9), (0, 0, 0), 3, 600, 0xffffff)
        view("Khronos PBR Neutral", "None", 0.25)
    else:
        world(0xeef4ff, 1.0)
        area((-10, -6, 9), (0, 0, 0), 5, 1700, 0xffffff); area((11, -4, -6), (0, 0, 0), 5, 900, 0xffd4de); area((0, 4, 9), (0, 0, 0), 10, 900, 0xffffff, 2.0)
        view("Khronos PBR Neutral", "None", 0.0)

def bloom():
    """Thin leaves around one point, each lying on the next, with the light behind them."""
    pal = [(0x1c0530, 0x7c1550, 0xff4f5e), (0x240634, 0x9a1c4e, 0xff7a5a)] if DARK else [(0xe0201a, 0xff6a1f, 0xffc65e), (0xe83a1a, 0xff8a2c, 0xffe39a)]
    r = np.linspace(0, 1, 420); q = np.linspace(-1, 1, 260)
    R, Q = np.meshgrid(r, q, indexing="ij")
    i = 0
    for ring, (count, long, span, high, turn) in enumerate([(15, 11.5, 0.42, 0.0, 0.0), (13, 9.0, 0.46, 0.95, 0.13), (11, 6.6, 0.52, 1.85, 0.31), (9, 4.4, 0.60, 2.65, 0.07)]):
        for j in range(count):
            a0 = j * 2 * math.pi / count + turn
            # Its width grows with the distance and closes in a round tip.
            tip = np.sqrt(np.clip(1 - ((R - 0.62) / 0.38).clip(0, 1) ** 2.0, 0, 1))
            ang = a0 + Q * span * tip * (0.55 + 0.45 * R)
            rad = R * long * (1 - 0.05 * (Q * tip) ** 2)
            # Like tiles on a roof: one side above its neighbour, the other below.
            e = Q * tip
            z = high + 0.78 * e * (0.35 + R) + 0.050 * (R * long) ** 1.55 + 0.75 * R ** 3.5 - 0.55 * e ** 2 * R ** 2 + 0.16 * np.sin(R * 6 + e * 2.6 + i) * R ** 1.5
            P = np.stack([rad * np.sin(ang), rad * np.cos(ang), z], -1)
            c0, c1, c2 = pal[i % 2]
            m = Nodes(f"leaf{i}"); u, v = m.uv()
            col = m.ramp(m.math("ADD", v, m.math("MULTIPLY", u, 0.12)), [(0.05, c0), (0.48, c1), (1.0, c2)])
            m.link(col, m.b.inputs["Base Color"]); m.put(Roughness=0.38, Sheen_Weight=0.30, Sheen_Roughness=0.35, Coat_Weight=0.25, Coat_Roughness=0.18)
            tr = m.new("ShaderNodeBsdfTranslucent"); m.link(col, tr.inputs[0]); mx = m.new("ShaderNodeMixShader"); mx.inputs[0].default_value = 0.42
            out = next(x for x in m.t.nodes if x.type == "OUTPUT_MATERIAL"); m.link(m.b.outputs[0], mx.inputs[1]); m.link(tr.outputs[0], mx.inputs[2]); m.link(mx.outputs[0], out.inputs["Surface"])
            grid(f"leaf{i}", P, m.m); i += 1
    camera((0.6, -6.5, 18.5), (0.6, 4.4, 1.0), lens=60, fstop=0.8, focus=18.6)
    if DARK:
        world(0x1a0c3c, 0.45); area((0, 6, -7), (0, 4, 0), 14, 3000, 0xff6a80); area((-11, 13, 8), (0, 4, 1), 3, 2600, 0x9fb0ff); area((10, -4, 7), (0, 4, 1), 5, 700, 0xff9a78)
        view("Khronos PBR Neutral", "None", 0.45)
    else:
        world(0xffe9d0, 0.42); area((0, 6, -7), (0, 4, 0), 14, 3600, 0xffd9a0); area((-11, 13, 8), (0, 4, 1), 3, 4200, 0xfff4e0); area((10, -4, 7), (0, 4, 1), 6, 500, 0xffb8a0)
        view("Khronos PBR Neutral", "None", 0.0)

def dunes():
    """Sand to the horizon and the light low above it."""
    # Finer near the camera, where one looks at every ripple, and along the crest, which has to be sharp.
    v = np.linspace(0, 1, 1900); y = -14 + 9 * v + 420 * v ** 3.6
    line = lambda y: -3.0 + 15 * np.sin(y * 0.052 - 0.55) * np.clip((y + 16) / 48, 0.05, 1.0) + 0.6 * np.sin(y * 0.17 + 1.0)
    u = np.linspace(-1, 1, 1601); u = np.sign(u) * (0.25 * np.abs(u) + 0.75 * np.abs(u) ** 2.6)
    wide = 26 + (y + 14) * 1.05
    Y = np.broadcast_to(y[:, None], (len(y), len(u)))
    X = line(np.minimum(y, 110))[:, None] + u[None, :] * wide[:, None]
    def ridge(x, y, turn, long, sharp, seed, warp):
        px, py = x * math.cos(turn) + y * math.sin(turn), -x * math.sin(turn) + y * math.cos(turn)
        p = px / long + warp * noise2(px / long * 0.55 + 3, py / long * 0.42 + 7, seed) + 0.32 * noise2(px / long * 0.9, py / long * 0.8, seed + 5)
        t = p - np.floor(p)
        # Up with the wind slowly, down behind the crest at once.
        a = np.where(t < 0.72, (t / 0.72) ** 1.55, ((1 - t) / 0.28) ** 1.12)
        much = 0.55 + 0.45 * noise2(px / long * 0.35 + 11, py / long * 0.30 + 1, seed + 9)
        return a * much
    far = np.clip((Y - 110) / 170, 0, 1)
    def dune(crest, top, steep, bulge=0.35, seed=14):
        d = X - crest; q = np.abs(d)
        windward = top - 0.27 * q * (1 - bulge * np.exp(-(q / 10) ** 2)) - 0.0022 * d ** 2
        lee = top - steep * q + 0.05 * q * noise2(X / 7, Y / 11, seed)
        return np.where(d < 0, windward, lee)
    def join(a, b, k):
        return np.maximum(a, b) + k * np.exp(-np.abs(a - b) / k) * 0.35
    hero = dune(line(np.minimum(Y, 110)), 2.6 + 13.5 * np.exp(-((Y - 74) / 42) ** 2) + 0.9 * np.sin(Y * 0.09), 0.58)
    second = dune(46 + 10 * np.sin(Y * 0.035 + 1.2), 13 * np.exp(-((Y - 128) / 34) ** 2) - 1.5, 0.55, seed=3)
    third = dune(-58 + 12 * np.sin(Y * 0.030 + 0.2), 17 * np.exp(-((Y - 175) / 45) ** 2) - 1.5, 0.55, seed=5)
    floor = 1.1 * ridge(X, Y, 0.95, 26.0, 1, 21, 0.9) + 0.35 * noise2(X / 9, Y / 9, 8) - 0.8
    Z = join(join(join(floor, hero, 1.2), second, 1.5), third, 1.5)
    Z = Z + far * (13.0 * ridge(X, Y, 1.32, 150.0, 1, 33, 0.8) + 4.0 * ridge(X, Y, 0.9, 60.0, 1, 40, 0.9))
    m = Nodes("sand"); g = m.new("ShaderNodeNewGeometry"); sep = m.new("ShaderNodeSeparateXYZ"); m.link(g.outputs["Position"], sep.inputs[0])
    big = m.new("ShaderNodeTexNoise"); big.inputs["Scale"].default_value = 0.05; big.inputs["Detail"].default_value = 2; m.link(g.outputs["Position"], big.inputs["Vector"])
    base = m.ramp(big.outputs[0], [(0.30, 0x7c6a86 if DARK else 0xe69a5c), (0.70, 0x9384a0 if DARK else 0xf3b379)])
    grain = m.new("ShaderNodeTexNoise"); grain.inputs["Scale"].default_value = 60; grain.inputs["Detail"].default_value = 2; m.link(g.outputs["Position"], grain.inputs["Vector"])
    m.link(m.mix(m.math("MULTIPLY", grain.outputs[0], 0.22), base, rgb(0x5a4a68 if DARK else 0xc4713a)), m.b.inputs["Base Color"])
    m.put(Roughness=0.86, Sheen_Weight=0.25, Sheen_Roughness=0.5, Specular_IOR_Level=0.25)
    # Ripples across the wind, bent and broken, and grains on them.
    wave = m.new("ShaderNodeTexWave"); wave.inputs["Scale"].default_value = 2.6; wave.inputs["Distortion"].default_value = 5.5; wave.inputs["Detail"].default_value = 2.0; wave.inputs["Detail Scale"].default_value = 0.55
    mp = m.new("ShaderNodeMapping"); mp.inputs["Rotation"].default_value = (0, 0, 0.95); m.link(g.outputs["Position"], mp.inputs["Vector"]); m.link(mp.outputs[0], wave.inputs["Vector"])
    b1 = m.new("ShaderNodeBump"); b1.inputs["Strength"].default_value = 0.16; b1.inputs["Distance"].default_value = 0.03; m.link(wave.outputs[1], b1.inputs["Height"])
    b2 = m.new("ShaderNodeBump"); b2.inputs["Strength"].default_value = 0.25; b2.inputs["Distance"].default_value = 0.01; m.link(grain.outputs[0], b2.inputs["Height"]); m.link(b1.outputs[0], b2.inputs["Normal"]); m.link(b2.outputs[0], m.b.inputs["Normal"])
    # Air: the further away, the more of the colour of the sky.
    cd = m.new("ShaderNodeCameraData"); fade = m.math("SUBTRACT", 1.0, m.math("POWER", 2.718, m.math("MULTIPLY", cd.outputs["View Distance"], -1 / 210.0)))
    lp = m.new("ShaderNodeLightPath"); em = m.new("ShaderNodeEmission"); em.inputs[0].default_value = rgb(0x5a4a98 if DARK else 0xffcba4); em.inputs[1].default_value = 0.42 if DARK else 0.92
    mx = m.new("ShaderNodeMixShader"); m.link(m.math("MULTIPLY", fade, lp.outputs["Is Camera Ray"]), mx.inputs[0])
    out = next(x for x in m.t.nodes if x.type == "OUTPUT_MATERIAL"); m.link(m.b.outputs[0], mx.inputs[1]); m.link(em.outputs[0], mx.inputs[2]); m.link(mx.outputs[0], out.inputs["Surface"])
    grid("sand", np.stack([X, Y, Z], -1), m.m)
    
    cam = camera((-9.5, -15, 9.6), (4.0, 60, 7.4), lens=35)
    # Air between the dunes, thicker with the distance.
    w = world(0x88b8ff, 1.0); nt = w.node_tree; bg = next(x for x in nt.nodes if x.type == "BACKGROUND")
    tc = nt.nodes.new("ShaderNodeTexCoord"); sp = nt.nodes.new("ShaderNodeSeparateXYZ"); nt.links.new(tc.outputs["Generated"], sp.inputs[0])
    rp = nt.nodes.new("ShaderNodeValToRGB"); e = rp.color_ramp; e.interpolation = "EASE"
    sky = [(0.0, 0x5d4a86), (0.05, 0x5b4c92), (0.16, 0x2c2f74), (0.45, 0x0c1238), (1.0, 0x050820)] if DARK else [(0.0, 0xffcf9e), (0.05, 0xffd2a4), (0.16, 0xf3c9b4), (0.40, 0x86b4e6), (1.0, 0x2f6fc4)]
    e.elements[0].position, e.elements[0].color = sky[0][0], rgb(sky[0][1]); e.elements[1].position, e.elements[1].color = sky[-1][0], rgb(sky[-1][1])
    for p, c in sky[1:-1]: q = e.elements.new(p); q.color = rgb(c)
    nt.links.new(sp.outputs[2], rp.inputs[0]); nt.links.new(rp.outputs[0], bg.inputs[0]); bg.inputs[1].default_value = 0.8 if DARK else 0.95
    l = bpy.data.lights.new("sun", "SUN"); l.energy = 3.4 if DARK else 5.6; l.angle = math.radians(0.8); l.color = rgb(0xb8c8ff if DARK else 0xffc98a)[:3]
    o = bpy.data.objects.new("sun", l); sc.collection.objects.link(o); o.rotation_euler = Vector((0.88, 0.06, -0.30)).to_track_quat("-Z", "Y").to_euler()
    ml = sc.view_layers[0]; ml.use_pass_mist = True
    view("Khronos PBR Neutral", "None", 0.45 if DARK else 0.0)

def lake():
    """Mountains above still water, with mist between them."""
    n = 2000
    v = np.linspace(0, 1, n); y = 30 + 420 * v ** 1.5; u = np.linspace(-1, 1, n)
    X = u[None, :] * (60 + y * 0.95)[:, None]; Y = np.broadcast_to(y[:, None], X.shape)
    def terrain(x, y, seed):
        """Hills on hills; where it is steep already the small ones are left out, as if rain had washed them away."""
        rs = np.random.RandomState(seed); g = rs.uniform(-1, 1, (256, 256)); h = np.zeros_like(x); dx = np.zeros_like(x); dy = np.zeros_like(x); amp = 1.0
        px, py = x.copy(), y.copy()
        for o in range(11):
            xi, yi = np.floor(px).astype(int), np.floor(py).astype(int); a, b = px - xi, py - yi
            ua, ub = a ** 3 * (a * (a * 6 - 15) + 10), b ** 3 * (b * (b * 6 - 15) + 10); da, db = 30 * a * a * (a * (a - 2) + 1), 30 * b * b * (b * (b - 2) + 1)
            f = lambda i, j: g[(yi + j) % 256, (xi + i) % 256]
            A, B, C, D = f(0, 0), f(1, 0), f(0, 1), f(1, 1); k1, k2, k4 = B - A, C - A, A - B - C + D
            val = A + k1 * ua + k2 * ub + k4 * ua * ub
            dx += da * (k1 + k4 * ub); dy += db * (k2 + k4 * ua)
            h += amp * val / (1 + 0.95 * (dx * dx + dy * dy)); amp *= 0.5
            px, py = 1.6 * px - 1.2 * py, 1.2 * px + 1.6 * py
        return h
    base = terrain(X / 62 + 4.3, Y / 62 + 1.7, 12)
    # No needles: the higher, the harder to get higher still.
    base = np.where(base > 0.35, 0.35 + 0.42 * np.tanh((base - 0.35) / 0.42), base)
    rise = np.clip((Y - 95) / 150, 0, 1) ** 1.15
    valley = 1 - 0.72 * np.exp(-((X - 14 - Y * 0.05) / (26 + Y * 0.12)) ** 2)
    Z = (base * 52 + 40) * rise * valley - 5 + 3.0 * terrain(X / 16, Y / 16, 5) * np.clip((Y - 60) / 60, 0, 1)
    Z = np.where(Y < 60, -6, Z)
    m = Nodes("rock"); g = m.new("ShaderNodeNewGeometry"); sep = m.new("ShaderNodeSeparateXYZ"); m.link(g.outputs["Position"], sep.inputs[0]); nn = m.new("ShaderNodeSeparateXYZ"); m.link(g.outputs["Normal"], nn.inputs[0])
    tex = m.new("ShaderNodeTexNoise"); tex.inputs["Scale"].default_value = 0.09; tex.inputs["Detail"].default_value = 9; tex.inputs["Roughness"].default_value = 0.62; m.link(g.outputs["Position"], tex.inputs["Vector"])
    rock = m.ramp(tex.outputs[0], [(0.30, 0x3c4048), (0.55, 0x5e6068), (0.75, 0x85827f)]); wood = m.ramp(tex.outputs[0], [(0.35, 0x16281e), (0.70, 0x2e4a30)])
    low = m.ramp(m.math("ADD", m.math("DIVIDE", sep.outputs[2], 60.0), m.math("MULTIPLY", tex.outputs[0], 0.25)), [(0.22, 0x000000), (0.36, 0xffffff)])
    high = m.ramp(m.math("ADD", m.math("ADD", m.math("DIVIDE", sep.outputs[2], 90.0), m.math("MULTIPLY", tex.outputs[0], 0.45)), m.math("MULTIPLY", nn.outputs[2], 0.55)), [(0.92, 0x000000), (1.02, 0xffffff)])
    c1 = m.mix(low, wood, rock); c2 = m.mix(high, c1, rgb(0xf4f7ff)); m.link(c2, m.b.inputs["Base Color"]); m.put(Roughness=0.85, Specular_IOR_Level=0.2)
    bp = m.new("ShaderNodeBump"); bp.inputs["Strength"].default_value = 0.5; bp.inputs["Distance"].default_value = 1.2; t2 = m.new("ShaderNodeTexNoise"); t2.inputs["Scale"].default_value = 0.5; t2.inputs["Detail"].default_value = 8; m.link(g.outputs["Position"], t2.inputs["Vector"]); m.link(t2.outputs[0], bp.inputs["Height"]); m.link(bp.outputs[0], m.b.inputs["Normal"])
    def air(m, col, strength, far, low=0.0):
        cd = m.new("ShaderNodeCameraData"); g = m.new("ShaderNodeNewGeometry"); z = m.new("ShaderNodeSeparateXYZ"); m.link(g.outputs["Position"], z.inputs[0])
        fade = m.math("SUBTRACT", 1.0, m.math("POWER", 2.718, m.math("MULTIPLY", cd.outputs["View Distance"], -1 / far)))
        # Mist lies on the water and thins out upwards.
        mist = m.math("MULTIPLY", m.math("POWER", 2.718, m.math("MULTIPLY", m.math("MAXIMUM", z.outputs[2], 0.0), -1 / 7.5)), low)
        fac = m.math("MINIMUM", m.math("ADD", fade, m.math("MULTIPLY", mist, fade)), 0.97)
        em = m.new("ShaderNodeEmission"); em.inputs[0].default_value = rgb(col); em.inputs[1].default_value = strength
        mx = m.new("ShaderNodeMixShader"); m.link(fac, mx.inputs[0]); out = next(x for x in m.t.nodes if x.type == "OUTPUT_MATERIAL")
        m.link(m.b.outputs[0], mx.inputs[1]); m.link(em.outputs[0], mx.inputs[2]); m.link(mx.outputs[0], out.inputs["Surface"])
    air(m, 0x4b4a8c if DARK else 0xcfe0f6, 0.40 if DARK else 0.95, 420.0, 1.6)
    grid("land", np.stack([X, Y, Z], -1), m.m)
    w = Nodes("water"); w.put(Base_Color=rgb(0x0a1a30 if DARK else 0x123a50), Roughness=0.03, IOR=1.33, Specular_IOR_Level=0.8)
    g = w.new("ShaderNodeNewGeometry"); mp = w.new("ShaderNodeMapping"); mp.inputs["Scale"].default_value = (0.35, 1.6, 1); w.link(g.outputs["Position"], mp.inputs["Vector"]); tx = w.new("ShaderNodeTexNoise"); tx.inputs["Scale"].default_value = 0.8; tx.inputs["Detail"].default_value = 3; w.link(mp.outputs[0], tx.inputs["Vector"])
    bp = w.new("ShaderNodeBump"); bp.inputs["Strength"].default_value = 0.10; bp.inputs["Distance"].default_value = 0.05; w.link(tx.outputs[0], bp.inputs["Height"]); w.link(bp.outputs[0], w.b.inputs["Normal"])
    gx, gy = np.meshgrid(np.linspace(-600, 600, 3), np.linspace(-20, 600, 3)); grid("water", np.stack([gx, gy, np.zeros_like(gx)], -1), w.m)
    camera((0, -4, 3.2), (6, 160, 21), lens=30)
    wd = world(0x88b8ff, 1.0); nt = wd.node_tree; bg = next(x for x in nt.nodes if x.type == "BACKGROUND")
    tc = nt.nodes.new("ShaderNodeTexCoord"); sp = nt.nodes.new("ShaderNodeSeparateXYZ"); nt.links.new(tc.outputs["Generated"], sp.inputs[0])
    rp = nt.nodes.new("ShaderNodeValToRGB"); e = rp.color_ramp; e.interpolation = "EASE"
    sky = [(0.0, 0x8a5a92), (0.10, 0x7d5596), (0.24, 0x3c3c86), (0.5, 0x121a4c), (1.0, 0x060a26)] if DARK else [(0.0, 0xffe6d2), (0.10, 0xf6e4e0), (0.24, 0xb7d6f4), (0.5, 0x5f9fe2), (1.0, 0x2c6fc6)]
    e.elements[0].position, e.elements[0].color = sky[0][0], rgb(sky[0][1]); e.elements[1].position, e.elements[1].color = sky[-1][0], rgb(sky[-1][1])
    for p, c in sky[1:-1]: q = e.elements.new(p); q.color = rgb(c)
    nt.links.new(sp.outputs[2], rp.inputs[0]); nt.links.new(rp.outputs[0], bg.inputs[0]); bg.inputs[1].default_value = 0.75 if DARK else 0.9
    l = bpy.data.lights.new("sun", "SUN"); l.energy = 1.6 if DARK else 4.6; l.angle = math.radians(0.6); l.color = rgb(0xffa0a8 if DARK else 0xffdcb0)[:3]
    o = bpy.data.objects.new("sun", l); sc.collection.objects.link(o); o.rotation_euler = Vector((0.80, 0.42, -0.36)).to_track_quat("-Z", "Y").to_euler()
    view("Khronos PBR Neutral", "None", 0.4 if DARK else 0.0)

def pearls():
    """Balls of satin glass, large and small, in a coloured light."""
    rs = np.random.RandomState(11); balls = [(-4.6, 0.4, 0.2, 2.75), (4.9, 1.2, 1.3, 2.35), (0.9, -0.6, -1.9, 1.55)]
    tries = 0
    while len(balls) < 46 and tries < 60000:
        tries += 1; rad = 0.16 + 1.15 * rs.rand() ** 3; q = (rs.uniform(-10.5, 10.5), rs.uniform(-2.5, 4.5), rs.uniform(-6, 6), rad)
        if all((q[0] - b[0]) ** 2 + (q[1] - b[1]) ** 2 + (q[2] - b[2]) ** 2 > (rad + b[3] + 0.10) ** 2 for b in balls): balls.append(q)
    n = Nodes("back"); u, v = n.uv()
    stops = [(0.0, 0x090c30), (0.5, 0x1d1660), (1.0, 0x5a1a5e)] if DARK else [(0.0, 0x8ec5ff), (0.45, 0xd6d8ff), (1.0, 0xffc7c4)]
    c = n.ramp(n.math("ADD", n.math("MULTIPLY", u, 0.65), n.math("MULTIPLY", v, 0.35)), stops); em = n.new("ShaderNodeEmission"); n.link(c, em.inputs[0]); em.inputs[1].default_value = 0.85
    n.link(em.outputs[0], next(x for x in n.t.nodes if x.type == "OUTPUT_MATERIAL").inputs["Surface"])
    gx, gz = np.meshgrid(np.linspace(-20, 20, 3), np.linspace(-12, 12, 3)); grid("back", np.stack([gx, np.full_like(gx, 9.0), gz], -1), n.m)
    pal = [(0x2f7bff, 0x9a5cff), (0xff5f9c, 0xffa262), (0x18b8f0, 0x3f7bff), (0x8f5cff, 0xff6fb0), (0xff8a5c, 0xffd08a), (0x5f7bff, 0x35d6e6)]
    for i, (x, y, z, rad) in enumerate(balls):
        bpy.ops.mesh.primitive_uv_sphere_add(segments=160, ring_count=80, radius=rad, location=(x, y, z), rotation=(rs.uniform(0.2, 1.1), rs.uniform(-0.5, 0.5), rs.uniform(0, 6)))
        o = bpy.context.object
        for pl in o.data.polygons: pl.use_smooth = True
        a, b = pal[i % len(pal)] if i > 2 else pal[(0, 1, 3)[i]]
        m = Nodes(f"pearl{i}"); tc = m.new("ShaderNodeTexCoord"); sp = m.new("ShaderNodeSeparateXYZ"); m.link(tc.outputs["Generated"], sp.inputs[0])
        col = m.ramp(sp.outputs[2], [(0.12, a), (0.88, b)]); m.link(col, m.b.inputs["Base Color"])
        m.put(Roughness=0.34, Subsurface_Weight=0.55, Subsurface_Scale=0.8 * rad, Coat_Weight=0.8, Coat_Roughness=0.24, Coat_IOR=1.45, Sheen_Weight=0.25, Thin_Film_Thickness=380.0, Thin_Film_IOR=1.33)
        o.data.materials.append(m.m)
    camera((0, -21, 0.4), (0, 0, 0), lens=54, fstop=0.75, focus=20.0)
    if DARK:
        world(0x2a2470, 0.55); area((-9, -9, 10), (0, 0, 0), 5, 2400, 0xa9b8ff); area((11, -5, -7), (0, 0, 0), 5, 1700, 0xff7fae); area((0, 6, 10), (0, 0, 0), 9, 1300, 0x8f8dff)
        view("Khronos PBR Neutral", "None", 0.35)
    else:
        world(0xeaf0ff, 0.85); area((-9, -9, 10), (0, 0, 0), 5, 2700, 0xffffff); area((11, -5, -7), (0, 0, 0), 6, 1000, 0xffc4d4); area((0, 6, 10), (0, 0, 0), 9, 900, 0xffffff)
        view("Khronos PBR Neutral", "None", 0.0)

globals()[SCENE]()
sc.render.filepath = OUT
bpy.ops.render.render(write_still=True)
print("DONE", SCENE, a[1])
