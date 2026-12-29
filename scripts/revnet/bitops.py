from dataclasses import asdict, dataclass


@dataclass
class ProjectionCost:
    macs: int = 0
    partial_products: int = 0
    product_add_slices: int = 0
    selection_bits: int = 0
    exponent_slices: int = 0
    accumulator_slices: int = 0
    register_bits: int = 0
    weight_bits: int = 0
    activation_bits: int = 0

    def schoolbook(self, count, w, a):
        self.partial_products += 2 * count * w * a
        self.product_add_slices += 2 * count * sum(w + a - j for j in range(w))

    def projection(self, kind, inputs, outputs):
        count = inputs * outputs
        self.macs += count
        if kind in ("baseline", "reversible-fp"):
            w = a = 32
            self.schoolbook(count, 24, 24)
            self.exponent_slices += 2 * 9 * count
            self.selection_bits += 4 * count
            self.accumulator_slices += 32 * count
        elif kind == "mxfp4":
            if inputs % 32:
                raise ValueError("Expected complete MXFP4 blocks")
            w = a = 4
            blocks = count // 32
            self.weight_bits += blocks * 8
            self.activation_bits += inputs // 32 * 8
            self.register_bits += 2 * blocks * 8
            twice_magnitudes = (0, 1, 2, 3, 4, 6, 8, 12)
            toggles = sum(code.bit_count() for code in twice_magnitudes)
            self.selection_bits += count * (2 * 2 * toggles + 4)
            self.schoolbook(count, 4, 4)
            self.exponent_slices += 2 * 9 * blocks
            self.accumulator_slices += count * (1 + (32 * 12 * 12).bit_length())
            self.accumulator_slices += blocks * 32
        else:
            w, a, largest_weight = {
                "w8a8": (8, 8, 127),
                "w4a8": (4, 8, 7),
                "w4a4": (4, 4, 7),
                "w2a8": (2, 8, 2),
                "fitted": (2, 8, 1),
                "ternary": (2, 8, 1),
            }[kind]
            self.weight_bits += 32 * (1 if kind == "ternary" else outputs)
            self.activation_bits += 32
            if w == 2:
                self.selection_bits += 2 * count * a
                if kind == "w2a8":
                    self.selection_bits += 2 * count * (a + 1)
            else:
                self.schoolbook(count, w, a)
            bound = inputs * largest_weight * ((1 << (a - 1)) - 1)
            self.accumulator_slices += count * (1 + bound.bit_length())
        self.register_bits += 2 * count * a
        self.weight_bits += count * w
        self.activation_bits += inputs * a


def projection_bitops(kind, width, layers):
    if min(width, layers) < 1:
        raise ValueError("Expected positive dimensions")
    layer = ProjectionCost()
    for inputs, outputs in ((1, 3), (1, 1), (1, 2), (2, 1)):
        layer.projection(kind, inputs * width, outputs * width)
    result = {key: layers * value for key, value in asdict(layer).items()}
    result["bit_ops"] = sum(
        result[key]
        for key in (
            "partial_products",
            "product_add_slices",
            "selection_bits",
            "exponent_slices",
            "accumulator_slices",
            "register_bits",
        )
    )
    return result
