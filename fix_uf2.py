import sys

def convert_uf2_family(in_path, out_path, new_family_id=0xe48bff59):
    with open(in_path, 'rb') as f:
        data = bytearray(f.read())
        
    for i in range(0, len(data), 512):
        # Bytes 8-11: flags. Check if family ID is present (flag 0x2000)
        flags = int.from_bytes(data[i+8:i+12], 'little')
        if flags & 0x2000:
            old_family = int.from_bytes(data[i+28:i+32], 'little')
            if old_family == 0xe48bff56:
                data[i+28:i+32] = new_family_id.to_bytes(4, 'little')
                
    with open(out_path, 'wb') as f:
        f.write(data)

if __name__ == '__main__':
    convert_uf2_family(sys.argv[1], sys.argv[2])
