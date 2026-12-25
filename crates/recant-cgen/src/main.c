static int rc_usage(const char *argv0)
{
    fprintf(stderr, "usage: %s [--backward] [--store W,W,...] [--input W,W,... | --input-file F] [--output-bytes] [--quiet]\n"
            "--input-file F: the input words are F's byte count, then one word per byte (exit 7\n"
            "when F cannot be read); --output-bytes: each output word's low byte goes to stdout,\n"
            "and the run line to stderr; --quiet leaves out the run line of a run that ends\n"
            "(with no --output-bytes, so also its output words);\n"
            "--store @F and --input @F read the word list from F;\n"
            "the words are decimal or 0x hexadecimal, separated by commas; --store is the\n"
            "variables then the data memory (left-out trailing memory words are 0);\n"
            "the program has no fuel: a recursion that uses more than RC_MAX_STACK\n"
            "bytes of stack or RC_MAX_DEPTH nested calls stops with SFuel\n", argv0);
    return 2;
}

static const size_t rc_vars = RC_NVARS;

static int rc_file_words(const char *path)
{
    FILE *f = fopen(path, "rb");
    size_t cap = 4096;
    int c;
    if (f == NULL) {
        fprintf(stderr, "%s: cannot open\n", path);
        return 0;
    }
    rc_in = (uint32_t *)malloc(cap * sizeof *rc_in);
    rc_in_len = 1;
    while (rc_in != NULL && (c = fgetc(f)) != EOF) {
        if (rc_in_len == cap) {
            uint32_t *grown = (uint32_t *)realloc(rc_in, 2 * cap * sizeof *rc_in);
            if (grown == NULL) {
                free(rc_in);
            }
            rc_in = grown;
            cap *= 2;
        }
        if (rc_in != NULL) {
            rc_in[rc_in_len++] = (uint32_t)c;
        }
    }
    if (rc_in == NULL || ferror(f) || (uint64_t)(rc_in_len - 1) > 0xffffffffu) {
        fclose(f);
        fprintf(stderr, "%s: cannot read\n", path);
        return 0;
    }
    fclose(f);
    rc_in[0] = (uint32_t)(rc_in_len - 1);
    return 1;
}

static int rc_words(const char *s, uint32_t **out, size_t *n)
{
    size_t cap = 0;
    int more = 0;
    *out = NULL;
    *n = 0;
    while (*s != '\0' || more) {
        const char *p = s;
        int hex;
        int digits = 0;
        uint64_t w = 0;
        while (*p == ' ') {
            p++;
        }
        if (*p == '\0' && !more) {
            break;
        }
        hex = p[0] == '0' && (p[1] == 'x' || p[1] == 'X');
        p += hex ? 2 : 0;
        for (;; p++) {
            int d;
            if (*p >= '0' && *p <= '9') {
                d = *p - '0';
            } else if (hex && *p >= 'a' && *p <= 'f') {
                d = *p - 'a' + 10;
            } else if (hex && *p >= 'A' && *p <= 'F') {
                d = *p - 'A' + 10;
            } else {
                break;
            }
            w = w * (hex ? 16u : 10u) + (uint64_t)d;
            if (w > 0xffffffffu) {
                return 0;
            }
            digits++;
        }
        if (digits == 0) {
            return 0;
        }
        while (*p == ' ') {
            p++;
        }
        more = *p == ',';
        if (more) {
            p++;
        } else if (*p != '\0') {
            return 0;
        }
        if (*n == cap) {
            uint32_t *grown;
            cap = cap ? 2 * cap : 16;
            grown = (uint32_t *)realloc(*out, cap * sizeof **out);
            if (grown == NULL) {
                return 0;
            }
            *out = grown;
        }
        (*out)[(*n)++] = (uint32_t)w;
        s = p;
    }
    return 1;
}

static char *rc_text(const char *v)
{
    FILE *f;
    char *text;
    size_t len = 0;
    size_t cap = 4096;
    int c;
    if (v[0] != '@') {
        text = (char *)malloc(strlen(v) + 1);
        if (text != NULL) {
            strcpy(text, v);
        }
        return text;
    }
    f = fopen(v + 1, "rb");
    if (f == NULL) {
        return NULL;
    }
    text = (char *)malloc(cap);
    while (text != NULL && (c = fgetc(f)) != EOF) {
        if (len + 1 == cap) {
            char *grown = (char *)realloc(text, 2 * cap);
            if (grown == NULL) {
                free(text);
            }
            text = grown;
            cap *= 2;
        }
        if (text != NULL) {
            text[len++] = (char)c;
        }
    }
    if (ferror(f)) {
        free(text);
        text = NULL;
    } else if (text != NULL) {
        text[len] = '\0';
    }
    fclose(f);
    return text;
}

static int rc_list(const char *v, uint32_t **out, size_t *n)
{
    char *text = rc_text(v);
    int ok = text != NULL && rc_words(text, out, n);
    free(text);
    return ok;
}

int main(int argc, char **argv)
{
    uint32_t v[RC_NVARS + 1];
    int back = 0;
    int quiet = 0;
    const char *store = NULL;
    const char *input = NULL;
    const char *input_file = NULL;
    int i;
    size_t k;
    rc_stack_base = (uintptr_t)&back;
    memset(v, 0, sizeof v);
    for (i = 1; i < argc; i++) {
        if (strcmp(argv[i], "--backward") == 0) {
            back = 1;
        } else if (strcmp(argv[i], "--store") == 0 && i + 1 < argc) {
            store = argv[++i];
        } else if (strcmp(argv[i], "--input") == 0 && i + 1 < argc && input_file == NULL) {
            input = argv[++i];
        } else if (strcmp(argv[i], "--input-file") == 0 && i + 1 < argc && input == NULL && input_file == NULL) {
            input_file = argv[++i];
        } else if (strcmp(argv[i], "--output-bytes") == 0) {
            rc_bytes = 1;
        } else if (strcmp(argv[i], "--quiet") == 0) {
            quiet = 1;
        } else {
            return rc_usage(argv[0]);
        }
    }
    if (store != NULL) {
        uint32_t *w;
        size_t n;
        if (!rc_list(store, &w, &n)) {
            return rc_usage(argv[0]);
        }
        if (n < rc_vars) {
            fprintf(stderr, "--store has %lu word%s for %lu variable%s; it leaves out the last %lu\n", (unsigned long)n, n == 1 ? "" : "s", (unsigned long)rc_vars, rc_vars == 1 ? "" : "s", (unsigned long)(rc_vars - n));
            return 2;
        }
        if (n > rc_vars && !RC_MEMORY) {
            fprintf(stderr, "--store has %lu words; the program has %lu variables\n", (unsigned long)n, (unsigned long)rc_vars);
            return 2;
        }
        if (RC_MEMORY && rc_vars + RC_MSIZE > n) {
            uint32_t *grown = (uint32_t *)realloc(w, (rc_vars + RC_MSIZE + 1) * sizeof *w);
            if (grown == NULL) {
                fputs("recant: out of memory\n", stderr);
                return 8;
            }
            memset(grown + n, 0, (rc_vars + RC_MSIZE + 1 - n) * sizeof *w);
            w = grown;
            n = rc_vars + RC_MSIZE;
        }
        if (n > 0) {
            memcpy(v, w, rc_vars * sizeof *w);
        }
        rc_m = n > rc_vars ? w + rc_vars : NULL;
        rc_msize = (uint32_t)(n - rc_vars);
    } else if (RC_MEMORY && RC_MSIZE > 0) {
        rc_m = (uint32_t *)calloc(RC_MSIZE + 1, sizeof *rc_m);
        if (rc_m == NULL) {
            fputs("recant: out of memory\n", stderr);
            return 8;
        }
        rc_msize = (uint32_t)RC_MSIZE;
    }
    if (input != NULL && !rc_list(input, &rc_in, &rc_in_len)) {
        return rc_usage(argv[0]);
    }
    if (input_file != NULL && !rc_file_words(input_file)) {
        return 7;
    }
    if (back) {
        rc_main_b(v);
    } else {
        rc_main_f(v);
    }
    if (quiet) {
        return 0;
    }
    fputc('[', rc_line());
    for (k = 0; k < rc_vars; k++) {
        fprintf(rc_line(), "%s%lu", k ? ", " : "", (unsigned long)v[k]);
    }
    for (k = 0; k < rc_msize; k++) {
        fprintf(rc_line(), "%s%lu", k + rc_vars ? ", " : "", (unsigned long)rc_m[k]);
    }
    fputc(']', rc_line());
    rc_print_out();
    fputc('\n', rc_line());
    return 0;
}
