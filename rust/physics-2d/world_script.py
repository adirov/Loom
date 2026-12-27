from enum import IntEnum
from struct import pack
from typing import NamedTuple

from geometry_cases import BOX, CAPSULE, CIRCLE, POLYGON, SEGMENT, geometry


class Op(IntEnum):
    WORLD = 0
    BODY = 1
    SHAPE = 2
    JOINT = 3
    GROUND = 4
    DESTROY_BODY = 5
    DESTROY_SHAPE_OWNER = 6
    DESTROY_JOINT = 7
    VELOCITY = 8
    ANGULAR_VELOCITY = 9
    TRANSFORM = 10
    IMPULSE = 11
    ANGULAR_IMPULSE = 12
    FORCE = 13
    TORQUE = 14
    WAKE = 15
    SLEEP = 16
    GRAVITY = 17
    TARGET = 18
    ANCHOR = 19
    MOTOR = 20
    STEP = 21
    SNAPSHOT = 22
    RAY = 23
    POINT = 24
    REGION = 25
    CAST = 26
    INTERPOLATE = 27
    CONFIGURE = 28
    TURNS = 29
    BOX_CAST = 30


class Command(NamedTuple):
    op: Op
    step: int
    label: str
    payload: bytes


BODY_TYPES = ("static", "kinematic", "dynamic")
JOINT_TYPES = ("distance", "revolute", "weld", "mouse", "motor", "prismatic", "wheel")
ALL = 0xffffffff
ZERO = (0, 0)


def box(width, height, center=ZERO, angle=0, radius=0):
    return geometry(BOX, radius, (width / 2, height / 2, *center, angle))


def circle(radius, center=ZERO):
    return geometry(CIRCLE, radius, center)


def capsule(a, b, radius):
    return geometry(CAPSULE, radius, (*a, *b))


def polygon(points, radius=0):
    return geometry(POLYGON, radius, [value for point in points for value in point])


def segment(a, b):
    return geometry(SEGMENT, 0, (*a, *b))


def settings(gravity=(0, -10), contact_hertz=30, contact_damping_ratio=10, joint_hertz=60,
             joint_damping_ratio=2, contact_push_max_velocity=3, restitution_threshold=1,
             max_linear_speed=400, sleep_threshold=0.05, time_to_sleep=0.5, max_bodies=1 << 20,
             workers=1, enable_sleep=True, enable_continuous=True):
    return pack("<11fiiII", *gravity, contact_hertz, contact_damping_ratio, joint_hertz, joint_damping_ratio,
                contact_push_max_velocity, restitution_threshold, max_linear_speed, sleep_threshold, time_to_sleep,
                max_bodies, workers, enable_sleep, enable_continuous)


class Scene:
    def __init__(self, name, **options):
        self.name = name
        self.options = options
        self.commands = []
        self.number = 0
        self.bodies = []
        self.shapes = []
        self.joints = []
        self._emit(Op.WORLD, settings(**options))

    def _emit(self, op, payload=b"", label=""):
        self.commands.append(Command(op, self.number, label or op.name.lower(), payload))

    def _create(self, slots, op, payload, label):
        handle = len(slots)
        slots.append(label)
        self._emit(op, payload, f"{op.name.lower()}[{handle}] {label}")
        return handle

    def write(self, path):
        with path.open("wb") as stream:
            for command in self.commands:
                stream.write(pack("<II", command.op, len(command.payload) // 4))
                stream.write(command.payload)

    def configure(self, **changes):
        self.options.update(changes)
        self._emit(Op.CONFIGURE, settings(**self.options))

    def body(self, name, kind="dynamic", position=ZERO, angle=0, velocity=ZERO, angular_velocity=0,
             linear_damping=0, angular_damping=0, gravity_scale=1, bullet=False, fixed_rotation=False,
             awake=True, sleep_enabled=True, user_data=0):
        data = pack("<I9f4Ii", BODY_TYPES.index(kind), *position, angle, *velocity, angular_velocity,
                    linear_damping, angular_damping, gravity_scale, bullet, fixed_rotation, awake,
                    sleep_enabled, user_data)
        return self._create(self.bodies, Op.BODY, data, name)

    def ground(self):
        return self._create(self.bodies, Op.GROUND, b"", "ground")

    def shape(self, body, geometry, density=1, friction=0.6, restitution=0, rolling_resistance=0,
              sensor=False, one_way=False, events=True, category=1, mask=ALL, user_data=0):
        data = pack("<i4f5Ii", body, density, friction, restitution, rolling_resistance, sensor, one_way,
                    events, category, mask, user_data)
        return self._create(self.shapes, Op.SHAPE, data + geometry, f"on body[{body}]")

    def joint(self, kind, a, b, local_anchor_a=ZERO, local_anchor_b=ZERO, reference_angle=0,
              collide_connected=False, length=1, min_length=0, max_length=3.4028234663852886e38,
              enable_spring=False, hertz=0, damping_ratio=0, enable_limit=False, lower=0, upper=0,
              enable_motor=False, motor_speed=0, max_motor_torque=0, max_force=0, max_torque=0,
              target=ZERO, linear_offset=ZERO, angular_offset=0, linear_hertz=0, angular_hertz=0,
              local_axis_a=(1, 0)):
        data = pack("<Iii5fI3fI2fI2fI13f", JOINT_TYPES.index(kind), a, b, *local_anchor_a, *local_anchor_b,
                    reference_angle, collide_connected, length, min_length, max_length, enable_spring,
                    hertz, damping_ratio, enable_limit, lower, upper, enable_motor, motor_speed,
                    max_motor_torque, max_force, max_torque, *target, *linear_offset, angular_offset,
                    linear_hertz, angular_hertz, *local_axis_a)
        return self._create(self.joints, Op.JOINT, data, kind)

    def destroy_body(self, body):
        self._emit(Op.DESTROY_BODY, pack("<i", body))

    def destroy_shape_owner(self, shape):
        self._emit(Op.DESTROY_SHAPE_OWNER, pack("<i", shape))

    def destroy_joint(self, joint):
        self._emit(Op.DESTROY_JOINT, pack("<i", joint))

    def velocity(self, body, velocity):
        self._emit(Op.VELOCITY, pack("<i2f", body, *velocity))

    def angular_velocity(self, body, speed):
        self._emit(Op.ANGULAR_VELOCITY, pack("<if", body, speed))

    def transform(self, body, position, angle):
        self._emit(Op.TRANSFORM, pack("<i3f", body, *position, angle))

    def impulse(self, body, impulse, point=None):
        self._emit(Op.IMPULSE, pack("<i2fI2f", body, *impulse, point is not None, *(point or ZERO)))

    def angular_impulse(self, body, impulse):
        self._emit(Op.ANGULAR_IMPULSE, pack("<if", body, impulse))

    def force(self, body, force, point=None):
        self._emit(Op.FORCE, pack("<i2fI2f", body, *force, point is not None, *(point or ZERO)))

    def torque(self, body, torque):
        self._emit(Op.TORQUE, pack("<if", body, torque))

    def wake(self, body):
        self._emit(Op.WAKE, pack("<i", body))

    def sleep(self, body):
        self._emit(Op.SLEEP, pack("<i", body))

    def gravity(self, vector):
        self.options["gravity"] = vector
        self._emit(Op.GRAVITY, pack("<2f", *vector))

    def target(self, joint, target):
        self._emit(Op.TARGET, pack("<i2f", joint, *target))

    def anchor(self, joint, local):
        self._emit(Op.ANCHOR, pack("<i2f", joint, *local))

    def motor(self, joint, speed):
        self._emit(Op.MOTOR, pack("<if", joint, speed))

    def turns(self, body, angle):
        self._emit(Op.TURNS, pack("<if", body, angle))

    def step(self, dt=1 / 60, substeps=4):
        self.number += 1
        self._emit(Op.STEP, pack("<fi", dt, substeps))

    def steps(self, count, dt=1 / 60, substeps=4):
        for _ in range(count):
            self.step(dt, substeps)

    def snapshot(self):
        self._emit(Op.SNAPSHOT)

    def ray(self, a, b, mask=ALL):
        self._emit(Op.RAY, pack("<4fI", *a, *b, mask))

    def point(self, point, mask=ALL):
        self._emit(Op.POINT, pack("<2fI", *point, mask))

    def region(self, lower, upper, limit=64):
        self._emit(Op.REGION, pack("<4fi", *lower, *upper, limit))

    def cast(self, geometry, position, translation, angle=0, mask=ALL):
        self._emit(Op.CAST, geometry + pack("<5fI", *position, angle, *translation, mask))

    def box_cast(self, half_size, position, translation, radius=0, ignore=-1, category=ALL, mask=ALL, one_way=True,
                 skips_separating=False):
        self._emit(Op.BOX_CAST, pack("<7fi4I", *half_size, radius, *position, *translation, ignore, category, mask,
                                     one_way, skips_separating))

    def interpolate(self, body, alpha):
        self._emit(Op.INTERPOLATE, pack("<if", body, alpha), f"interpolate body[{body}]")
