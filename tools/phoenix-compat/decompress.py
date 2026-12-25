"""Stream a Brotli package to tar on runners without the Brotli CLI."""

import sys

import brotli


def main():
    decoder = brotli.Decompressor()
    with open(sys.argv[1], "rb") as package:
        while chunk := package.read(128 * 1024):
            sys.stdout.buffer.write(decoder.process(chunk))
    if not decoder.is_finished():
        raise ValueError("Incomplete Brotli package")


if __name__ == "__main__":
    main()
