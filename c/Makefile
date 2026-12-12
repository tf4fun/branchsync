CC ?= gcc
CFLAGS = -std=c99 -Wall -Wextra -Werror -Os -Iinclude -fcallgraph-info=su
OBJ = $(patsubst src/%.c,build/%.o,$(wildcard src/*.c))
.PHONY: all test clean
all: host/verify
build/%.o: src/%.c include/branchsync.h src/internal.h
	@mkdir -p build
	$(CC) $(CFLAGS) -c $< -o $@
build/stack.h: $(OBJ) host/stack.mjs
	node host/stack.mjs > $@.tmp
	mv $@.tmp $@
host/verify: host/verify.c build/stack.h $(OBJ)
	$(CC) $(filter-out -fcallgraph-info=su,$(CFLAGS)) -Ibuild $< $(OBJ) -Wl,--wrap=malloc,--wrap=calloc,--wrap=realloc -o $@
test: host/verify
	node host/vectors.mjs | host/verify --vectors
	node host/frames.mjs
clean:
	rm -rf build host/verify
