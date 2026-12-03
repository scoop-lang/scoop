typedef struct { double a, b, c, d; } Four;
typedef struct { double a, b, c, d, e, f; } Six;

Four advance_four(Four value) {
    value.a += 1.0;
    return value;
}

Six advance_six(Six value) {
    value.a += 1.0;
    return value;
}

void edit_six(Six *value) {
    value->a += value->f;
}
