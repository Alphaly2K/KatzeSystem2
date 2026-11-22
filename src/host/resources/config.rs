use crate::{
    Error, Result, read,
    resource::{XmlDocument, terminated},
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ArchiveEntry {
    pub name: Vec<u8>,
    pub category: Category,
    pub directory: Vec<u8>,
}

/// 启动配置中的 128 个类别槽位和 64 项必需归档编号。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchiveConfig {
    pub entries: [ArchiveEntry; 128],
    pub required: [i32; 64],
}

impl Default for ArchiveConfig {
    fn default() -> Self {
        Self {
            entries: std::array::from_fn(|_| ArchiveEntry::default()),
            required: [-1; 64],
        }
    }
}

impl ArchiveConfig {
    /// 接受已解码的 UTF-8 XML；字段保留 UTF-8 字节和字面实体文本。
    pub fn from_xml(input: &str) -> Result<Self> {
        let xml = XmlDocument::parse(input.as_bytes())?;
        let mut config = Self::default();
        if xml.root_name() != b"document" {
            return Ok(config);
        }
        for (index, entry) in config.entries.iter_mut().enumerate() {
            for (field, target, capacity) in [
                ("name", &mut entry.name, 32),
                ("int", &mut entry.category.prefix, 32),
                ("ext", &mut entry.category.extension, 8),
                ("dir", &mut entry.directory, 260),
            ] {
                let path = format!("INT/int{index:02}/{field}");
                if let Some(value) = xml.text(path.as_bytes())? {
                    if value.len() >= capacity {
                        return Err(Error::new(0, "资源类别字段超过基线容量"));
                    }
                    *target = value.to_vec();
                }
            }
        }
        for (index, value) in config.required.iter_mut().enumerate() {
            *value = xml.integer(format!("INT/need{index:02}").as_bytes(), u32::MAX)? as i32;
        }
        Ok(config)
    }

    /// 按名称忽略 ASCII 大小写查找，第一个相同名称的槽位优先。
    pub fn find(&self, name: &[u8]) -> Option<usize> {
        let name = terminated(name);
        self.entries
            .iter()
            .position(|entry| terminated(&entry.name).eq_ignore_ascii_case(name))
    }

    /// 带目录的名称直接返回；其余名称按显式类别补全。
    pub fn resolve(&self, category: &[u8], name: &[u8]) -> Result<Vec<u8>> {
        if has_directory(terminated(name)) {
            return Category::default().resolve(name);
        }
        let index = self
            .find(category)
            .ok_or_else(|| Error::new(0, "未注册的资源类别"))?;
        self.entries[index].category.resolve(name)
    }

    /// 使用启动配置补全 UTF-16 路径，保留原始名称的代码单元。
    pub fn resolve_utf16(&self, category: &[u8], name: &[u16]) -> Result<Vec<u16>> {
        fn xml_field(bytes: &[u8]) -> Result<&str> {
            std::str::from_utf8(terminated(bytes))
                .map_err(|_| Error::new(0, "资源类别字段包含无效 UTF-8"))
        }

        const MAX_UNITS: usize = read::MAX_BYTES / size_of::<u16>();
        let name = name.split(|&unit| unit == 0).next().unwrap_or_default();
        if name.len() > MAX_UNITS {
            return Err(Error::new(0, "资源名称过长"));
        }
        if name
            .iter()
            .rposition(|&unit| unit == u16::from(b'/') || unit == u16::from(b'\\'))
            .is_some_and(|index| index != 0)
        {
            return Ok(name.to_vec());
        }
        let index = self
            .find(category)
            .ok_or_else(|| Error::new(0, "未注册的资源类别"))?;
        let category = &self.entries[index].category;
        let prefix = xml_field(&category.prefix)?;
        let mut result: Vec<u16> = prefix.encode_utf16().collect();
        if !result.is_empty() {
            result.push(u16::from(b'/'));
        }
        result.extend_from_slice(name);
        if !name.contains(&u16::from(b'.')) {
            result.push(u16::from(b'.'));
            result.extend(xml_field(&category.extension)?.encode_utf16());
        }
        if result.len() > MAX_UNITS {
            return Err(Error::new(0, "资源名称过长"));
        }
        Ok(result)
    }

    /// 按类别的散装目录和扩展名补全相对文件路径；带目录的名称直接返回。
    pub fn resolve_file(&self, category: &[u8], name: &[u8]) -> Result<Vec<u8>> {
        let name = terminated(name);
        if name.len() > crate::read::MAX_BYTES {
            return Err(Error::new(0, "资源名称过长"));
        }
        let decoded = encoding_rs::SHIFT_JIS.decode_without_bom_handling(name).0;
        if decoded.rfind(['/', '\\']).is_some_and(|at| at != 0) {
            return Ok(name.to_vec());
        }
        let index = self
            .find(category)
            .ok_or_else(|| Error::new(0, "未注册的资源类别"))?;
        let entry = &self.entries[index];
        let directory = terminated(&entry.directory);
        let extension = terminated(&entry.category.extension);
        let mut path = Vec::new();
        if !directory.is_empty() {
            path.extend(directory);
            path.push(b'/');
        }
        path.extend(name);
        if !decoded.contains('.') {
            path.push(b'.');
            path.extend(extension);
        }
        if path.len() > crate::read::MAX_BYTES {
            return Err(Error::new(0, "资源名称过长"));
        }
        Ok(path)
    }

    /// 按槽位编号补全名称。
    ///
    /// 声音装载等入口携带 INT 槽位而非类别名；带目录的名称与按名称查询
    /// 一样直接返回，槽位超出 128 项时诊断。
    pub fn resolve_slot(&self, slot: u32, name: &[u8]) -> Result<Vec<u8>> {
        if has_directory(terminated(name)) {
            return Category::default().resolve(name);
        }
        let entry = self
            .entries
            .get(slot as usize)
            .ok_or_else(|| Error::new(0, "资源槽位超出配置容量"))?;
        entry.category.resolve(name)
    }
}

/// 由资源配置提供的虚拟名前缀和缺省扩展名；目录扫描使用基线 CP932 范围。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Category {
    pub prefix: Vec<u8>,
    pub extension: Vec<u8>,
}

impl Category {
    pub fn resolve(&self, name: &[u8]) -> Result<Vec<u8>> {
        let name = terminated(name);
        if has_directory(name) {
            if name.len() > read::MAX_BYTES {
                return Err(Error::new(0, "资源名称过长"));
            }
            return Ok(name.to_vec());
        }
        let prefix = terminated(&self.prefix);
        let extension = terminated(&self.extension);
        let has_extension = name
            .rsplit(|b| matches!(b, b'/' | b'\\'))
            .next()
            .unwrap()
            .contains(&b'.');
        let prefix_length = if prefix.is_empty() {
            0
        } else {
            prefix.len() + 1
        };
        let extension_length = if has_extension {
            0
        } else {
            extension.len() + 1
        };
        let length = name
            .len()
            .checked_add(prefix_length)
            .and_then(|n| n.checked_add(extension_length))
            .filter(|&n| n <= read::MAX_BYTES)
            .ok_or_else(|| Error::new(0, "资源名称过长"))?;
        let mut result = Vec::with_capacity(length);
        if !prefix.is_empty() {
            result.extend(prefix);
            result.push(b'/');
        }
        result.extend(name);
        if !has_extension {
            result.push(b'.');
            result.extend(extension);
        }
        Ok(result)
    }
}

fn has_directory(name: &[u8]) -> bool {
    let mut last_separator = 0;
    let mut i = 0;
    while i < name.len() {
        let lead = matches!(name[i], 0x81..=0x9f | 0xe0..=0xef);
        let trail = name
            .get(i + 1)
            .is_some_and(|b| matches!(b, 0x40..=0x7e | 0x80..=0xfc));
        if lead && trail {
            i += 2;
        } else {
            if matches!(name[i], b'/' | b'\\') {
                last_separator = i;
            }
            i += 1;
        }
    }
    last_separator != 0
}
