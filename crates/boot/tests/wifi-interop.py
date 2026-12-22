"""Read the synthetic fixture with Debian's libnm, without D-Bus or a radio.

The Rust tests check that the fixture is byte-for-byte identical to what the
boot code writes. Run this with python3 on Debian 13 with libnm0 installed.
"""
from ctypes import (
    CDLL, byref, c_char_p, c_int, c_size_t, c_uint, c_void_p, POINTER, string_at,
)
from pathlib import Path


def bind(library, name, result, *args):
    function = getattr(library, name)
    function.restype = result
    function.argtypes = args
    return function


def check(ok, reason):
    if not ok:
        raise SystemExit(reason)


def main():
    glib = CDLL("libglib-2.0.so.0")
    nm = CDLL("libnm.so.0")
    ptr, text, size, flag = c_void_p, c_char_p, c_size_t, c_uint
    create = bind(glib, "g_key_file_new", ptr)
    load = bind(glib, "g_key_file_load_from_data", c_int, ptr, text, size, flag, ptr)
    data = bind(glib, "g_bytes_get_data", ptr, ptr, POINTER(size))
    read = bind(nm, "nm_keyfile_read", ptr, ptr, text, flag, ptr, ptr, ptr)
    normalize = bind(nm, "nm_connection_normalize", c_int, ptr, ptr, ptr, ptr)
    verify = bind(nm, "nm_connection_verify", c_int, ptr, ptr)
    wireless = bind(nm, "nm_connection_get_setting_wireless", ptr, ptr)
    security = bind(nm, "nm_connection_get_setting_wireless_security", ptr, ptr)
    ssid = bind(nm, "nm_setting_wireless_get_ssid", ptr, ptr)
    psk = bind(nm, "nm_setting_wireless_security_get_psk", text, ptr)
    fixture = Path(__file__).with_name("network.fixture").read_bytes()
    keyfile = create()
    check(load(keyfile, fixture, len(fixture), 0, None), "GLib rejected the fixture")
    profile = read(keyfile, b"/run", 0, None, None, None)
    check(profile, "libnm rejected the fixture")
    check(normalize(profile, None, None, None), "Normalization failed")
    check(verify(profile, None), "NetworkManager rejected the connection")
    wifi, auth = wireless(profile), security(profile)
    check(wifi and auth, "Missing Wi-Fi settings")
    length = size()
    name = data(ssid(wifi), byref(length))
    check(name and string_at(name, length.value) == " 1;Ø# ".encode(), "SSID changed")
    check(psk(auth) == b" a#;=\\s b ", "PSK changed")
    print("NetworkManager preserved the exact Wi-Fi name and password.")


if __name__ == "__main__":
    main()
