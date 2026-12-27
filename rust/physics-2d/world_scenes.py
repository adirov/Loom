import math
from random import Random

from world_random import mixed
from world_script import ALL, Scene, box, capsule, circle, polygon, segment


def floor(s, width=32):
    body = s.body("floor", kind="static", position=(0, -0.5))
    s.shape(body, box(width, 1), friction=0.8)
    return body


def stack(workers, kind, pyramid, rows=8, columns=6, duration=360):
    name = "pyramid" if pyramid else "pile"
    s = Scene(f"{kind}-{name}-{rows}x{columns}", workers=workers)
    base = floor(s, 48)
    shapes = {
        "box": box(0.98, 0.98),
        "circle": circle(0.49),
        "capsule": capsule((-0.17, 0), (0.17, 0), 0.32),
    }
    if not pyramid:
        for side in (-1, 1):
            s.shape(base, box(0.4, 30, center=(side * (columns / 2 + 0.45), 15)))
    pitch = 0.67 if kind == "capsule" else 1.01
    for row in range(rows):
        count = rows - row if pyramid else columns
        for col in range(count):
            x = (col - (count - 1) / 2) * 1.01
            y = 0.55 + row * pitch
            if not pyramid:
                x += 0.08 * (-1)**row
                y += (col % 3) * 0.16 + row * 0.14
            angle = 0 if pyramid else (col % 5 - 2) * 0.065
            body = s.body(f"row{row}-col{col}", position=(x, y), angle=angle)
            s.shape(body, shapes[kind], friction=0.7, rolling_resistance=0.015)
    s.steps(duration // 2)
    s.impulse(body, (1.6, 2.2), point=(x + 0.2, y))
    s.steps(duration - duration // 2)
    return s


def joint_scene(workers, kind):
    s = Scene(f"joint-{kind}", workers=workers, joint_hertz=45, joint_damping_ratio=1.5)
    floor(s)
    a = s.body("support", kind="static", position=(0, 4))
    b = s.body("load", position=(0.25, 2.25), velocity=(2, 0), angular_velocity=-0.4)
    s.shape(b, circle(0.55) if kind == "wheel" else box(1.1, 0.7, radius=0.05))
    options = {
        "distance": dict(length=1.5, min_length=1, max_length=2, enable_limit=True),
        "revolute": dict(local_anchor_b=(-0.25, 1.75), lower=-0.8, upper=0.65, enable_limit=True),
        "weld": dict(local_anchor_a=(0, -1.75), reference_angle=0.12, linear_hertz=4, angular_hertz=2),
        "mouse": dict(target=(0.5, 2.5), max_force=85, local_anchor_b=(0.2, 0)),
        "motor": dict(linear_offset=(1, -1.5), angular_offset=0.75, max_force=36, max_torque=9),
        "prismatic": dict(local_anchor_a=(0, -1.75), local_axis_a=(3, 1), lower=-1, upper=1.2, enable_limit=True),
        "wheel": dict(local_anchor_a=(0, -1.75), local_axis_a=(0, 2), lower=-0.65, upper=0.5, enable_limit=True),
    }[kind]
    if kind in ("revolute", "prismatic", "wheel"):
        options.update(enable_motor=True, motor_speed=3.5, max_motor_torque=14)
    if kind != "motor":
        options.update(enable_spring=True, hertz=2.5, damping_ratio=0.45)
    joint = s.joint(kind, -1 if kind == "mouse" else a, b, **options)
    s.steps(90)
    s.impulse(b, (4, -5), point=(0.6, 3))
    if kind == "mouse":
        s.target(joint, (-2, 4))
    elif options.get("enable_motor"):
        s.motor(joint, -6)
    s.steps(90, dt=1/120, substeps=2)
    s.anchor(joint, (0.1, -0.3))
    s.transform(b, (-0.5, 2), 3.15)
    s.steps(90)
    s.destroy_joint(joint)
    s.snapshot()
    s.steps(100)
    return s


def chain(workers):
    s = Scene("joint-chain", workers=workers)
    floor(s)
    previous = s.ground()
    for i in range(10):
        link = s.body(f"link-{i}", position=(i + 0.5, 6))
        s.shape(link, box(1, 0.25), density=2)
        anchor = (0, 6) if i == 0 else (0.5, 0)
        s.joint("weld" if i % 3 == 2 else "revolute", previous, link,
                local_anchor_a=anchor, local_anchor_b=(-0.5, 0), collide_connected=i % 2 == 0)
        previous = link
    s.steps(180)
    s.angular_impulse(link, 0.75)
    s.steps(240)
    return s


def bullets(workers, continuous):
    s = Scene(f"bullets-{continuous}", workers=workers, gravity=(0, 0), max_linear_speed=1200,
              enable_continuous=continuous)
    wall = s.body("thin-wall", kind="static")
    s.shape(wall, box(0.04, 14), restitution=0.6)
    shapes = [circle(0.12), box(0.22, 0.28), capsule((-0.15, 0), (0.15, 0), 0.09),
              polygon([(-0.2, -0.12), (0.2, 0), (-0.2, 0.12)])]
    for i, shape in enumerate(shapes):
        shot = s.body(f"shot-{i}", position=(-4 - i, i * 2 - 5), velocity=(620, 0),
                      angular_velocity=i * 2, bullet=True)
        s.shape(shot, shape, restitution=0.8)
    target = s.body("moving-target", position=(6, 5), velocity=(-4, 0))
    s.shape(target, box(0.08, 1.5), density=6)
    fast = s.body("return-shot", position=(11, 5), velocity=(-590, 0), bullet=True)
    s.shape(fast, circle(0.16))
    s.steps(8, dt=1/30, substeps=1)
    for angle in (0.0, 0.4, -0.7):
        s.transform(wall, (0, 0), angle)
        s.transform(fast, (-3, 0), 0)
        s.velocity(fast, (450, 1))
        s.steps(16)
    return s


def sleep_wake(workers):
    s = Scene("sleep-wake", workers=workers, time_to_sleep=0.35)
    base = floor(s)
    platform = s.body("lift", kind="kinematic", position=(0, 1))
    s.shape(platform, box(6, 0.4))
    for i in range(5):
        b = s.body(f"box-{i}", position=(0, 1.8 + i * 1.02))
        s.shape(b, box(1, 1))
    s.steps(300)
    s.wake(b)
    s.step()
    s.sleep(b)
    s.snapshot()
    s.steps(50)
    s.velocity(platform, (0, 1.5))
    s.steps(50)
    s.velocity(platform, (0, 0))
    s.steps(180)
    s.transform(platform, (5, 2), 0.12)
    s.steps(160)
    s.shape(base, box(4, 0.5, center=(0, 0.6)))
    s.steps(90)
    tilt = s.body("tilt", kind="static", position=(-8, 0.5))
    s.shape(tilt, box(3, 1))
    s.shape(s.body("rider", position=(-8, 1.6)), box(0.5, 0.5))
    s.steps(200)
    s.transform(tilt, (-8, 0.5), 0.05)
    s.snapshot()
    s.steps(200)
    s.transform(tilt, (-8, 0.4), 0.05)
    s.snapshot()
    s.steps(30)
    return s


def edges(workers):
    s = Scene("tile-edges", workers=workers, max_bodies=70)
    floor = s.body("tiles", kind="static")
    for i in range(-20, 20):
        s.shape(floor, box(1, 1, center=(i + 0.5, -0.5 + (i % 10 == 0) * 0.0004)), friction=0.2)
    wall = s.body("wall", kind="static", position=(20, 0))
    for i in range(14):
        s.shape(wall, box(1, 1, center=(0.5, i + 0.5)), friction=0)
    lane = s.body("moving-tiles", kind="kinematic", position=(-20, 6), velocity=(1, 0))
    for i in range(12):
        s.shape(lane, box(0.5, 0.3, center=(i * 0.5, 0)))
    s.ground()
    forms = box(0.3, 0.3), circle(0.2), box(0.6, 0.2, radius=0.03), capsule((-0.1, 0), (0.1, 0), 0.12)
    for i in range(64):
        body = s.body(f"slider-{i}", position=(i % 16 * 2.3 - 18, 0.3 + i // 16 * 1.7), angle=i % 3 * 0.3,
                      velocity=((i % 9 - 4) * 5, -(i % 5) * 6), bullet=i % 7 == 0)
        s.shape(body, forms[i % 4], friction=0.1, restitution=(i % 6 == 0) * 0.5)
    s.body("one-more")
    s.body("over-limit")
    for i in range(300):
        if i % 25 == 0:
            for k in range(1, 6):
                s.impulse(body - k * 3, (k * 0.4 - 1, 0.3))
        s.step()
    return s


def ropes(workers):
    s = Scene("ropes", workers=workers)
    s.shape(s.ground(), box(80, 1, center=(0, -9)))
    beam = s.body("beam", kind="kinematic", velocity=(0.5, 0), angular_velocity=-0.1)
    joints = []
    for rope in range(14):
        x = rope * 1.5 - 10
        last = beam if rope % 3 else s.body(f"hook-{rope}", kind="static", position=(x, 0))
        for i in range(9):
            body = s.body(f"link-{rope}-{i}", position=(x + i * 0.5 + 0.25, -0.02 * i), fixed_rotation=rope == 13)
            s.shape(body, capsule((-0.2, 0), (0.2, 0), 0.06), density=1 + rope % 4)
            start = (x, 0) if i == 0 and rope % 3 else (0, 0) if i == 0 else (0.25, 0)
            kind = "weld" if i == 4 and rope % 5 == 2 else "revolute"
            joints.append(s.joint(kind, last, body, local_anchor_a=start, local_anchor_b=(-0.25, 0),
                                  lower=-0.4, upper=0.3 + rope * 0.05, enable_limit=rope % 4 > 1,
                                  enable_motor=rope % 2 == 1, motor_speed=rope - 6, max_motor_torque=0.2 * rope))
            last = body
    for i in range(24):
        s.steps(12)
        s.impulse(1 + i % 14 * 9 + i % 7, (2 - i % 5, 3))
        if i % 6 == 5:
            s.destroy_joint(joints[i * 5])
    return s


def pendulums(workers):
    s = Scene("pendulums", workers=workers)
    posts = [s.body(f"post-{i}", kind="static", position=(i * 40, 0)) for i in range(4)]
    joints = []
    for turn, (post, x) in enumerate(((post, i * 40) for i, post in enumerate(posts))):
        for i in range(11):
            far = 1e12 if turn == 2 and i in (1, 6) else 0
            last, start = post, (i * 3 - 15, 0)
            for link in range(3):
                position = (x + i * 3 - 15 + link + 0.5, 0)
                body = s.body(f"bob-{turn}-{i}-{link}", position=position, velocity=(i - 5, 2 * link))
                heavy = turn == 1 and i % 4 == 1
                s.shape(body, box(*((1e6, 1e6) if heavy else (0.8, 0.2))), density=1e12 if heavy else 1 + i, mask=0)
                if link or not heavy:
                    joints.append(s.joint("revolute", last, body, local_anchor_a=start, lower=-0.5, upper=0.5,
                                          local_anchor_b=(far - 0.5, far), enable_limit=turn == 0 and i > 8))
                last, start = body, (0.5, 0)
    s.steps(60)
    for i in range(6):
        for bob in range(33):
            for turn in (0, 3):
                (s.sleep if turn // 3 == i % 2 else s.wake)(posts[-1] + 1 + turn * 33 + bob)
        s.steps(1 + i)
    for i in range(0, 27, 3):
        s.destroy_joint(joints[i])
        s.joint("revolute", posts[1], posts[-1] + 1 + i, local_anchor_a=(i, 5), local_anchor_b=(-0.5, 0))
    s.steps(30)
    return s


def turns(workers):
    s = Scene("counted-turns", workers=workers, gravity=(0, -3))
    a = s.body("hub", kind="static")
    b = s.body("arm", position=(1, 0), angular_velocity=9)
    s.shape(b, box(2, 0.2))
    s.joint("revolute", a, b, local_anchor_b=(-1, 0), lower=-9, upper=11, enable_limit=True,
            reference_angle=0.4, enable_motor=True, motor_speed=8, max_motor_torque=40)
    c = s.body("tip", position=(2.5, 0))
    s.shape(c, circle(0.2))
    s.joint("revolute", b, c, local_anchor_a=(1.5, 0), lower=-2, upper=3, enable_limit=True)
    for i in range(16):
        s.steps(20)
        for body, angle in ((a, i * 0.9 - 7), (b, 3.1415 - i), (c, (i - 8) * 1.7), (-1, 0), (b, math.nan)):
            s.turns(body, angle)
        s.transform(b, (math.cos(i), math.sin(i)), i)
    return s


def crowd(workers, rolling):
    s = Scene("rolling-crowd" if rolling else "crowd", workers=workers, max_bodies=1400)
    box_of_all = floor(s, 40)
    for side in (-1, 1):
        s.shape(box_of_all, box(1, 60, center=(side * 20.5, 30)))
    s.shape(box_of_all, box(12, 3, center=(0, 6)), sensor=True)
    wedge = polygon([(-0.5, -0.4), (0.5, -0.3), (0, 0.5)])
    forms = box(0.8, 0.8), circle(0.45), capsule((-0.25, 0), (0.25, 0), 0.3), wedge
    for i in range(1200):
        x, y = (i % 40 - 19.5) * 0.98, 0.6 + i // 40 * 0.97
        body = s.body(f"one-{i}", position=(x + i % 7 * 0.01, y), angle=i % 11 * 0.2, velocity=(i % 5 - 2, -2),
                      bullet=i % 97 == 0)
        s.shape(body, forms[i % 4], friction=0.3 + i % 3 * 0.2, restitution=(i % 13 == 0) * 0.4,
                rolling_resistance=(rolling and i % 3 == 0) * 0.02, events=i % 5 == 0)
    links = [s.joint("revolute", body - k, body - k - 1, local_anchor_a=(0.49, 0), local_anchor_b=(-0.49, 0))
             for k in range(0, 60, 2)]
    s.steps(25)
    for k in range(90):
        s.velocity(body - k * 13, ((-1) ** k * 60, 25))
    s.steps(25)
    s.destroy_joint(links[0])
    return s


def storm(workers):
    s = Scene("storm", workers=workers, gravity=(0, 0), max_bodies=500)
    walls = s.body("walls", kind="static")
    for i in range(24):
        turn = i * math.tau / 24
        s.shape(walls, box(0.1, 6, center=(16 * math.cos(turn), 16 * math.sin(turn)), angle=turn), restitution=1)
    dart = polygon([(-0.2, -0.1), (0.2, 0), (-0.1, 0.2)])
    forms = circle(0.1), box(0.2, 0.3), capsule((-0.15, 0), (0.15, 0), 0.06), dart
    for i in range(400):
        turn, reach = i * 2.4, 0.6 * math.sqrt(i + 1)
        speed = 0 if i % 10 == 0 else 90 + i % 7 * 20
        body = s.body(f"shot-{i}", position=(reach * math.cos(turn), reach * math.sin(turn)), angle=i,
                      velocity=(speed * math.cos(turn), speed * math.sin(turn)), bullet=i % 3 != 0)
        s.shape(body, forms[i % 4], restitution=1, friction=i % 2 * 0.3)
    s.steps(60)
    return s


def platforms(workers):
    s = Scene("one-way-and-sensors", workers=workers, gravity=(0, 10))
    fixed = s.body("bridge", kind="static")
    s.shape(fixed, box(9, 0.25), one_way=True)
    s.shape(fixed, box(8, 1, center=(0, -1.5)), sensor=True)
    s.shape(fixed, circle(0.8, center=(0, 1)), sensor=True)
    for i in range(4):
        b = s.body(f"jumper-{i}", position=(i * 1.6 - 2.4, 2), velocity=(0, -10-i))
        s.shape(b, circle(0.3), events=i != 2)
    mover = s.body("kinematic-sensor", kind="kinematic", position=(-6, 0), velocity=(3, 0))
    s.shape(mover, box(0.4, 4), sensor=True)
    s.steps(240)
    s.transform(b, (0, -2), 0)
    s.velocity(b, (0, 1))
    s.velocity(mover, (-3, 0))
    s.steps(120)
    s.destroy_body(mover)
    s.snapshot()
    s.steps(30)
    return s


def lifecycle(workers):
    s = Scene("creation-destruction", workers=workers)
    floor(s)
    a = s.body("left", position=(-0.4, 1))
    b = s.body("right", position=(0.4, 1))
    s.shape(a, circle(0.5))
    s.shape(b, circle(0.5))
    s.steps(60)
    for i in range(8):
        h = s.shape(s.body(f"sensor-{i}", kind="static", position=(0, 0.5)), box(5, 1), sensor=True)
        s.step()
        s.destroy_shape_owner(h)
        s.snapshot()
        j = s.joint("distance", a, b, length=1, collide_connected=False)
        s.steps(10)
        s.destroy_joint(j)
        s.shape(b, circle(0.2, center=(0, 0.45)), density=2, user_data=i + 1)
        s.steps(10)
        s.joint("weld", a, b, local_anchor_a=(0.5, 0), local_anchor_b=(-0.5, 0))
        s.step()
        s.destroy_body(b)
        s.snapshot()
        b = s.body(f"replacement-{i}", position=(0.45, 1.5), user_data=100 + i)
        s.shape(b, box(1, 1))
        s.transform(a, (-0.45, 1), 0)
        s.steps(45)
    return s


def queries(workers):
    s = Scene("queries", workers=workers, gravity=(0, 0))
    profiles = [circle(0.7), capsule((-0.5, 0), (0.5, 0), 0.25), box(1, 0.8, radius=0.08),
                polygon([(-0.7, -0.5), (0.5, -0.4), (0.5, 0.7), (-0.2, 0.8)]), segment((0, -1), (0, 1))]
    for i, geometry in enumerate(profiles):
        b = s.body(f"obstacle-{i}", kind="static", position=(i * 2 - 4, 0), angle=i * 0.23)
        s.shape(b, geometry, category=1 << i)
    sensor = s.body("sensor", kind="static", position=(-6, 0))
    s.shape(sensor, circle(0.6), sensor=True, category=32)
    probe = s.body("probe", position=(-5, 1.1), velocity=(2, 0), angular_velocity=0.8)
    s.shape(probe, box(1, 0.6), category=64, mask=0)
    s.shape(probe, circle(0.2, center=(0.5, -0.6)), category=64, mask=0)
    for i in range(300):
        s.step()
        mask = (0xffffffff, 0, 1 << (i % 7), 63)[i % 4]
        x = i / 30 - 5
        s.ray((-8, 0), (8, 0), mask=mask)
        s.ray((x, 3), (x, -3))
        s.point((x, 0), mask=mask)
        s.point((x, 0.6))
        s.region((x + 3, 1), (x - 3, -1), limit=i % 6)
        s.cast(profiles[i % 5], (x, -3), (0, 6), angle=i / 50, mask=mask)
        s.interpolate(probe, (-1, 0, 0.25, 0.5, 1, 2)[i % 6])
    s.ray((0, 0), (0, 0))
    s.cast(circle(0.2), (0, 0), (0, 0))
    s.cast(box(1, 1), (0, 0), (2, 0))
    return s


def admission(workers):
    s = Scene("invalid-inputs", workers=workers, max_bodies=2, gravity=(math.nan, 0))
    a = s.body("valid", position=(1, 1))
    s.shape(a, circle(0.3))
    for i, bad in enumerate((math.nan, math.inf, -math.inf, 1e20, -1e20)):
        s.body(f"bad-body-{i}", position=(bad, 0))
        s.shape(a, circle(bad))
        s.joint("mouse", -1, a, target=(0, bad))
        s.velocity(a, (bad, 0))
        s.angular_velocity(a, bad)
        s.transform(a, (bad, 0), 0)
        s.force(a, (0, bad))
        s.impulse(a, (1, 2), point=(bad, 0))
        s.ray((bad, 0), (1, 1))
        s.point((1, bad))
        s.region((1, 1), (bad, 2))
        s.cast(circle(0.2), (0, 0), (bad, 1))
        s.step(dt=bad)
    s.body("last")
    s.body("over-limit")
    s.ground()
    s.shape(-1, circle(1))
    s.joint("distance", -1, a)
    s.joint("weld", a, a)
    s.destroy_joint(-1)
    s.destroy_body(-1)
    s.sleep(-1)
    s.wake(-1)
    for dt in (0, 1e-8, 1e-7, 1, 1.001):
        s.step(dt=dt, substeps=0)
    s.step(substeps=128)
    for bad_id in (-2**31, 2**31 - 1):
        s.transform(bad_id, (1, 2), 0)
        s.velocity(bad_id, (2, 3))
        s.impulse(bad_id, (0, 1))
        s.motor(bad_id, 1)
        s.interpolate(bad_id, 0.5)
        s.destroy_shape_owner(bad_id)
        s.destroy_body(bad_id)
    s.snapshot()
    return s


def reconfigure(workers):
    s = Scene("compound-body", workers=workers, gravity=(0, 0), max_bodies=2)
    floor(s)
    b = s.body("offset", position=(-2, 4), user_data=-123, awake=False)
    first = s.shape(b, box(0.4, 1.5, center=(0.3, 0.1), angle=0.2), user_data=-7)
    s.shape(b, circle(0.35, center=(-0.6, 0.25)), density=2.5)
    s.destroy_shape_owner(first)
    s.snapshot()
    s.impulse(b, (3, -2))
    s.angular_impulse(b, 1.5)
    s.steps(30)
    s.configure(enable_sleep=False, gravity=(0, -7), max_linear_speed=3, contact_hertz=15, max_bodies=3)
    for _ in range(12):
        s.force(b, (-2, 1))
        s.torque(b, -1)
        s.step(substeps=16)
    s.configure(enable_sleep=True, max_linear_speed=400, time_to_sleep=0.25)
    s.steps(180)
    s.transform(b, (1, 1.25), -0.0)
    s.steps(90)
    return s


def random_scene(workers, seed):
    rng = Random(seed)
    s = Scene(f"random-{seed}", workers=workers, enable_sleep=seed % 2 == 0)
    floor(s)
    bodies = []
    for i in range(32):
        b = s.body(f"body-{i}", position=(rng.uniform(-5, 5), rng.uniform(1, 12)),
                   velocity=(rng.uniform(-2, 2), rng.uniform(-1, 1)), angle=rng.uniform(-3, 3),
                   angular_velocity=rng.uniform(-4, 4), linear_damping=rng.random() * 0.2,
                   angular_damping=rng.random() * 0.3, gravity_scale=rng.uniform(0.6, 1.4),
                   fixed_rotation=i % 11 == 0, awake=i % 9 != 0, sleep_enabled=i % 8 != 0)
        bodies.append(b)
        r = rng.uniform(0.18, 0.55)
        geometry = rng.choice((box(r * 2, r * 1.5), circle(r), capsule((-r, 0), (r, 0), r / 2),
                               polygon([(-r, -r), (r, -r), (0, r)], radius=0.03)))
        s.shape(b, geometry, density=rng.uniform(0.5, 2), friction=rng.random(), restitution=rng.random() * 0.6,
                rolling_resistance=rng.random() * 0.04, category=1 << (i % 3), mask=rng.randint(1, 7),
                sensor=i % 13 == 0, events=i % 5 != 0)
    for i in range(300):
        if i % 20 == 0:
            b = rng.choice(bodies)
            s.force(b, (rng.uniform(-50, 50), 60), point=(rng.uniform(-3, 3), 1))
            s.torque(b, rng.uniform(-5, 5))
            s.angular_velocity(b, rng.uniform(-1, 1))
        if i == 160:
            s.gravity((1, -8))
        s.step(dt=rng.choice((1/60, 1/90, 1/120)), substeps=rng.choice((1, 2, 4, 8)))
        if i % 10 == 0:
            x = rng.uniform(-5, 5)
            s.ray((x, 12), (-x, -1))
            s.point((x, 1))
            s.region((x, 0), (x + 2, 5))
            s.cast(circle(0.1), (x, 8), (0, -9))
    return s



def slopes(workers):
    s, rng = Scene("slopes", workers=workers, gravity=(0, 10)), Random(30)
    faces = []
    for i, angle in enumerate((0, 0.02, -0.3, 0.6, -0.9, 1.04, 1.06, -1.3, 3.1)):
        for radius in (0, 0.1):
            center = (i * 5, radius * 80)
            body = s.body(f"slope-{i}", kind="kinematic", position=center, angle=angle, velocity=(1, 0))
            s.shape(body, box(3, 0.4, radius=radius), one_way=True, category=2)
            faces.append((center, angle, 0.2, radius))
    wedge = s.body("wedge", kind="static", position=(-6, 0))
    s.shape(wedge, polygon([(-2, 1), (0, -1), (2, 1)]), one_way=True)
    s.shape(wedge, capsule((-2, -3), (2, -2.5), 0.2), one_way=True)
    s.shape(wedge, segment((-2, -5), (2, -5.5)), one_way=True)
    s.shape(wedge, circle(0.5, center=(0, -7)), one_way=True)
    loose = s.body("loose", position=(-6, 4), velocity=(0, 2))
    s.shape(loose, box(1, 1), category=4)
    for _ in range(1500):
        center, angle, height, slope_radius = rng.choice(faces)
        half = rng.choice(((0.4, 0.8), (0.4, 0), (0, 0.5), (0, 0)))
        radius = rng.choice((0, 0, 0.05))
        normal, along = (math.sin(angle), -math.cos(angle)), (math.cos(angle), math.sin(angle))
        shift, gap = rng.uniform(-1.7, 1.7), height + slope_radius + radius + rng.uniform(-0.002, 0.007)
        corner = (-half[0] if normal[0] > 0 else half[0], half[1])
        start = tuple(c + shift * a + gap * n - k for c, a, n, k in zip(center, along, normal, corner))
        move = rng.choice(((0, 0.3), (0.2, 0.1), (-0.2, 0.1), (0.5, 0), (0, -0.4), (0, 0), along,
                           (rng.uniform(-1, 1), rng.uniform(-1, 1))))
        s.box_cast(half, start, move, radius=radius, mask=rng.choice((ALL, 2, 4)), one_way=rng.random() < 0.9,
                   skips_separating=rng.random() < 0.5)
    for _ in range(700):
        half = rng.choice(((0.4, 0.8), (0.1, 0.1), (0, 0)))
        s.box_cast(half, (rng.uniform(-9, -3), rng.uniform(-9, 5)), (rng.uniform(-3, 3), rng.uniform(-3, 3)),
                   radius=rng.choice((0, 0.1)), ignore=rng.choice((-1, loose)), category=rng.choice((ALL, 1)),
                   one_way=rng.random() < 0.8, skips_separating=rng.random() < 0.5)
    for half, start, move, radius in (((-1, 1), (0, 0), (0, 1), 0), ((1, 1), (0, 2e12), (0, 1), 0),
                                      ((1, 1), (0, 0), (0, math.nan), 0), ((1, 1), (0, 0), (0, 1), -1)):
        s.box_cast(half, start, move, radius=radius)
    return s


def scenes(workers=1):
    for kind in ("box", "circle", "capsule"):
        for pyramid in (False, True):
            yield stack(workers, kind, pyramid)
    yield stack(workers, "box", False, rows=16, columns=18, duration=180)
    for kind in ("distance", "revolute", "weld", "mouse", "motor", "prismatic", "wheel"):
        yield joint_scene(workers, kind)
    yield chain(workers)
    yield bullets(workers, True)
    yield bullets(workers, False)
    yield sleep_wake(workers)
    yield platforms(workers)
    yield edges(workers)
    yield turns(workers)
    yield ropes(workers)
    yield pendulums(workers)
    yield lifecycle(workers)
    yield queries(workers)
    yield slopes(workers)
    yield admission(workers)
    yield reconfigure(workers)
    yield crowd(workers, False)
    yield crowd(workers, True)
    yield storm(workers)
    for seed in (2, 17, 53, 101, 360, 65537):
        yield random_scene(workers, seed)
    for seed in range(12):
        yield mixed(workers, seed)
