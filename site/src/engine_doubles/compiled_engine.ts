// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

// The magic and version of a module with no sections: https://webassembly.github.io/spec/core/binary/modules.html
const EMPTY_MODULE_BYTES = new Uint8Array([0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00]);

export const COMPILED_ENGINE = new WebAssembly.Module(EMPTY_MODULE_BYTES);
