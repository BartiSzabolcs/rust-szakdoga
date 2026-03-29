import sys

with open('src/main.rs', 'r') as f:
    content = f.read()

content = content.replace(
'''#[link_section = ".boot2"]
#[used]
pub static BOOT2: [u8; 256] = rp2040_boot2::BOOT_LOADER_GENERIC_03H;''',
'''#[link_section = ".start_block"]
#[used]
pub static IMAGE_DEF: hal::block::ImageDef = hal::block::ImageDef::secure_exe();'''
)

with open('src/main.rs', 'w') as f:
    f.write(content)
