import math
from random import Random

from world_script import ALL, JOINT_TYPES, Scene, box, capsule, circle, polygon, segment


def outline(rng, size):
    count = rng.randint(3, 8)
    turn = rng.uniform(0, math.tau)
    points = []
    for i in range(count):
        angle = turn + (i + rng.uniform(-0.3, 0.3)) * math.tau / count
        points.append((size * math.cos(angle), size * math.sin(angle)))
    return points


def form(rng, size, center=(0, 0)):
    x, y = center
    kind = rng.randrange(7)
    if kind == 0:
        return circle(size, center)
    if kind == 1:
        return capsule((x - size, y), (x + size * 0.7, y + size * 0.4), size * rng.uniform(0.2, 0.7))
    if kind == 2:
        return polygon([(x + a, y + b) for a, b in outline(rng, size)], radius=rng.choice((0, 0, 0.02, 0.1)))
    if kind == 3:
        return segment((x - size, y), (x + size, y - size * 0.2))
    return box(size * 2, size * rng.uniform(0.3, 2), center, rng.choice((0, 0, rng.uniform(-3, 3))),
               rng.choice((0, 0, 0, 0.04)))


def ground(s, rng):
    floor = s.body("tiles", kind="static")
    for i in range(-9, 9):
        height = rng.choice((1, 1, 1, 1.5, 1.0004))
        s.shape(floor, box(1, height, center=(i + 0.5, height / 2 - 1)), friction=rng.choice((0, 0.6, 1)),
                restitution=rng.choice((0, 0, 0.5)), events=i % 4 != 0)
    for side in (-9.5, 9.5):
        s.shape(floor, segment((side, -2), (side * 1.1, 14)))
    ledge = s.body("ledge", kind="static", position=(rng.uniform(-6, 6), rng.uniform(2, 5)))
    s.shape(ledge, box(rng.uniform(2, 6), 0.2), one_way=True)
    return [floor, ledge]


def options(rng, kind):
    def maybe(value, other=0):
        return rng.choice((value, value, other))

    lower, upper = rng.uniform(-1.5, 0.5), rng.uniform(-0.5, 1.5)
    return dict(
        local_anchor_a=(rng.uniform(-0.5, 0.5), rng.uniform(-0.5, 0.5)),
        local_anchor_b=(rng.uniform(-0.5, 0.5), rng.uniform(-0.5, 0.5)),
        reference_angle=maybe(rng.uniform(-3, 3)), collide_connected=rng.random() < 0.5,
        length=rng.uniform(0, 2.5), min_length=maybe(rng.uniform(0, 1)),
        max_length=maybe(rng.uniform(1, 3), 3.4028234663852886e38), enable_spring=rng.random() < 0.6,
        hertz=maybe(rng.uniform(0.5, 12)), damping_ratio=maybe(rng.uniform(0, 1.5)),
        enable_limit=rng.random() < 0.6, lower=lower, upper=upper, enable_motor=rng.random() < 0.5,
        motor_speed=maybe(rng.uniform(-6, 6)), max_motor_torque=maybe(rng.uniform(0, 60)),
        max_force=rng.uniform(0, 300), max_torque=rng.uniform(0, 50),
        target=(rng.uniform(-6, 6), rng.uniform(1, 8)), linear_offset=(rng.uniform(-1, 1), rng.uniform(-1, 1)),
        angular_offset=rng.uniform(-2, 2), linear_hertz=maybe(rng.uniform(1, 10)),
        angular_hertz=maybe(rng.uniform(1, 10)), local_axis_a=(rng.uniform(-1, 1), maybe(rng.uniform(-1, 1), 1)),
    )


class Mixed:
    def __init__(self, workers, seed, steps):
        self.rng = rng = Random(seed)
        gravity = rng.choice((0, 0, 2)), rng.choice((-10, -10, -30, 4))
        self.s = Scene(f"mixed-{seed}", workers=workers, gravity=gravity,
                       enable_sleep=rng.random() < 0.8, enable_continuous=rng.random() < 0.8,
                       time_to_sleep=rng.choice((0.1, 0.5)), sleep_threshold=rng.choice((0.05, 0.3)),
                       contact_push_max_velocity=rng.choice((3, 0.5)), restitution_threshold=rng.choice((1, 0.1)))
        self.bodies = ground(self.s, rng)
        self.joints = []
        for i in range(rng.randint(14, 30)):
            self.add(f"body-{i}")
        for _ in range(rng.randint(3, 12)):
            self.link()
        for number in range(steps):
            self.frame(number)

    def spot(self):
        return self.rng.uniform(-7, 7), self.rng.uniform(0, 10)

    def push(self, size):
        return self.rng.uniform(-size, size), self.rng.uniform(-size, size)

    def add(self, name):
        rng = self.rng
        kind = rng.choices(("dynamic", "kinematic", "static"), (12, 2, 1))[0]
        body = self.s.body(name, kind=kind, position=self.spot(), angle=rng.choice((0, 0, rng.uniform(-3, 3))),
                           velocity=self.push(3), angular_velocity=rng.choice((0, rng.uniform(-4, 4))),
                           linear_damping=rng.choice((0, 0.3)), angular_damping=rng.choice((0, 0.5)),
                           gravity_scale=rng.choice((1, 1, 0.2, -1)), bullet=rng.random() < 0.15,
                           fixed_rotation=rng.random() < 0.2, awake=rng.random() < 0.9,
                           sleep_enabled=rng.random() < 0.9, user_data=rng.randrange(1000))
        for part in range(rng.choice((1, 1, 1, 2, 3, 0))):
            center = (0, 0) if part == 0 else self.push(0.6)
            self.s.shape(body, form(rng, rng.choice((0.1, 0.3, 0.45, 0.8)), center),
                         density=rng.choice((1, 1, 0, 5, 0.1)), friction=rng.choice((0, 0.3, 0.6, 1.5)),
                         restitution=rng.choice((0, 0, 0.4, 1)), rolling_resistance=rng.choice((0, 0, 0.05)),
                         sensor=rng.random() < 0.1, one_way=rng.random() < 0.05, events=rng.random() < 0.8,
                         category=rng.choice((1, 1, 2, 4)), mask=rng.choice((0xffffffff, 0xffffffff, 1, 5)))
        self.bodies.append(body)

    def link(self):
        rng = self.rng
        kind = rng.choice(JOINT_TYPES)
        a, b = rng.choice(self.bodies), rng.choice(self.bodies)
        self.joints.append(self.s.joint(kind, a, b, **options(rng, kind)))

    def act(self):
        s, rng = self.s, self.rng
        body, joint = rng.choice(self.bodies), rng.choice(self.joints)
        point = rng.choice((None, self.spot()))
        rng.choice((
            lambda: s.velocity(body, rng.choice((self.push(6), self.push(200), (0, 0)))),
            lambda: s.angular_velocity(body, rng.choice((0, rng.uniform(-8, 8), rng.uniform(-900, 900)))),
            lambda: s.transform(body, self.spot(), rng.uniform(-4, 4)),
            lambda: s.turns(body, rng.uniform(-9, 9)),
            lambda: s.impulse(body, self.push(8), point),
            lambda: s.angular_impulse(body, rng.uniform(-3, 3)),
            lambda: s.force(body, self.push(300), point),
            lambda: s.torque(body, rng.uniform(-60, 60)),
            lambda: s.wake(body),
            lambda: s.sleep(body),
            lambda: s.target(joint, self.spot()),
            lambda: s.anchor(joint, self.push(0.8)),
            lambda: s.motor(joint, rng.choice((0, rng.uniform(-9, 9)))),
            lambda: s.destroy_joint(joint),
            lambda: s.destroy_body(body),
            lambda: self.add("late"),
            self.link,
        ))()

    def ask(self):
        s, rng = self.s, self.rng
        mask = rng.choice((0xffffffff, 1, 6))
        s.ray(self.spot(), self.spot(), mask=mask)
        s.point(self.spot(), mask=mask)
        s.region(self.spot(), self.spot(), limit=rng.choice((64, 3)))
        s.cast(form(rng, 0.3), self.spot(), self.push(9), angle=rng.uniform(-3, 3), mask=mask)
        half = rng.choice(((0.4, 0.8), (0, 0.6), (0, 0), (rng.uniform(0, 1), rng.uniform(0, 1))))
        s.box_cast(half, self.spot(), self.push(rng.choice((9, 0.2))), radius=rng.choice((0, 0, 0.1)),
                   ignore=rng.choice(self.bodies), category=rng.choice((ALL, 1, 6)), mask=mask,
                   one_way=rng.random() < 0.8, skips_separating=rng.random() < 0.5)
        s.interpolate(rng.choice(self.bodies), rng.random())

    def frame(self, number):
        rng = self.rng
        if number % 3 == 0:
            self.act()
        if number % 5 == 0:
            self.ask()
        if number % 70 == 69:
            self.s.configure(enable_sleep=rng.random() < 0.8, enable_continuous=rng.random() < 0.8,
                             contact_hertz=rng.choice((30, 60, 10)), max_linear_speed=rng.choice((400, 20)))
        self.s.step(dt=rng.choice((1 / 60, 1 / 60, 1 / 30, 1 / 240)), substeps=rng.choice((4, 4, 1, 8)))


def mixed(workers, seed, steps=150):
    return Mixed(workers, seed, steps).s
