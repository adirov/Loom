import io
import struct
import unittest

from compare import compare, DOMAINS


def stream(fields):
    data = bytearray(b"LTP1")
    for name, words in fields:
        label = name.encode()
        data.extend(struct.pack("<HI", len(label), len(words)))
        data.extend(label)
        for word in words:
            data.extend(struct.pack("<I", word))
    data.extend(struct.pack("<HI", 0, 0))
    return bytes(data)


def check(left, right, domains=("smoke",)):
    return compare(io.BytesIO(stream(left)), io.BytesIO(stream(right)), domains)


def smoke_fields():
    mesh = ("vertices.x", "vertices.y", "vertices.z", "vertices.normal",
            "vertices.color", "indices", "lo", "hi")
    fields = [("smoke.plane." + name, [1]) for name in mesh]
    fields.extend([("smoke.plane.triangles", [2]), ("smoke.plane.valid", [1])])
    fields.extend(("smoke.signed-zeros." + name, [1]) for name in mesh)
    fields.extend([("smoke.rng.words", [1, 2, 3, 4]), ("smoke.rng.floats", [1, 2, 3, 4])])
    return fields


class ComparisonTests(unittest.TestCase):
    def test_complete_selected_domain_is_accepted(self):
        fields = smoke_fields()
        self.assertEqual(check(fields, fields), (20, 26))

    def test_both_drivers_omit_a_field(self):
        fields = [field for field in smoke_fields() if field[0] != "smoke.plane.valid"]
        with self.assertRaisesRegex(ValueError, "smoke: expected 20 fields, found 19"):
            check(fields, fields)

    def test_both_drivers_add_a_field(self):
        fields = smoke_fields() + [("smoke.unexpected", [1])]
        with self.assertRaisesRegex(ValueError, "smoke: expected 20 fields, found 21"):
            check(fields, fields)

    def test_missing_field_in_only_one_reply_is_rejected(self):
        fields = smoke_fields()
        with self.assertRaisesRegex(ValueError, "Expected field smoke.plane.valid"):
            check(fields, [field for field in fields if field[0] != "smoke.plane.valid"])

    def test_each_domain_count_is_checked_individually(self):
        counts = (20, 1639, 881, 1096, 2051, 1107)
        for domain, count in zip(DOMAINS, counts, strict=True):
            with self.subTest(domain=domain):
                fields = [(f"{domain}.field{i}", []) for i in range(count)]
                self.assertEqual(check(fields, fields, (domain,)), (count, 0))
                with self.assertRaisesRegex(ValueError, f"{domain}: expected {count} fields, found {count - 1}"):
                    check(fields[:-1], fields[:-1], (domain,))

    def test_omissions_and_additions_in_different_domains_do_not_cancel(self):
        fields = smoke_fields()[:-1] + [(f"terrain.field{i}", []) for i in range(1640)]
        with self.assertRaisesRegex(ValueError, "smoke: expected 20 fields, found 19"):
            check(fields, fields, ("smoke", "terrain"))


if __name__ == "__main__":
    unittest.main()
