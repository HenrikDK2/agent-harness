//! A head that can take many shapes (GNM), read from its publisher's file: a zip of tables of numbers.

use crate::pixels::each;

const NOT: &str = "the file is not the head it should be";

pub struct Mesh {
    pub places: Vec<[f32; 3]>,
    pub triangles: Vec<[usize; 3]>,
    /// The vertex on the other side.
    pub mirror: Vec<usize>,
    /// The groups each vertex is in, as bits in the order they were asked for.
    pub parts: Vec<u32>,
    /// How every vertex moves with each of the ways a head can differ: its bones, then its look.
    ways: [Vec<u8>; 2],
}

/// The files in a zip, by name: how each is packed, how large it is, and its bytes.
struct Packed<'a>(Vec<(&'a [u8], u16, usize, &'a [u8])>);

fn number<const N: usize>(from: &[u8], at: usize) -> Option<usize> {
    Some(from.get(at..at + N)?.iter().rev().fold(0, |sum, b| sum << 8 | *b as usize))
}

impl<'a> Packed<'a> {
    fn read(file: &'a [u8]) -> Option<Packed<'a>> {
        let end = file.windows(4).rposition(|w| w == b"PK\x05\x06")?;
        let mut at = number::<4>(file, end + 16)?;
        let mut all = Vec::new();
        for _ in 0..number::<2>(file, end + 10)? {
            let (packed, size, name, begins) = (number::<4>(file, at + 20)?, number::<4>(file, at + 24)?, number::<2>(file, at + 28)?, number::<4>(file, at + 42)?);
            let from = begins + 30 + number::<2>(file, begins + 26)? + number::<2>(file, begins + 28)?;
            all.push((file.get(at + 46..at + 46 + name)?, number::<2>(file, at + 10)? as u16, size, file.get(from..from + packed)?));
            at += 46 + name + number::<2>(file, at + 30)? + number::<2>(file, at + 32)?;
        }
        Some(Packed(all))
    }

    /// The numbers of one table, four bytes each, and its sides.
    fn table(&self, name: &str) -> Option<(Vec<u8>, Vec<usize>)> {
        const MOST: usize = 200_000_000;
        let &(_, how, size, bytes) = self.0.iter().find(|f| f.0.strip_suffix(b".npy") == Some(name.as_bytes()))?;
        let mut all = match how {
            0 => bytes.to_vec(),
            8 if size < MOST => miniz_oxide::inflate::decompress_to_vec_with_limit(bytes, size).ok()?,
            _ => return None,
        };
        let from = 10 + number::<2>(&all, 8)?;
        let about = std::str::from_utf8(all.get(10..from)?).ok()?;
        if !all.starts_with(b"\x93NUMPY\x01") || !about.contains("'fortran_order': False") {
            return None;
        }
        let sides = about.split_once("'shape': (")?.1.split_once(')')?.0.split(',').filter_map(|v| v.trim().parse().ok()).collect();
        all.drain(..from);
        Some((all, sides))
    }
}

fn floats(bytes: &[u8]) -> impl Iterator<Item = f32> + '_ {
    bytes.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b))
}

fn threes(bytes: &[u8]) -> Vec<[f32; 3]> {
    floats(bytes).collect::<Vec<_>>().as_chunks::<3>().0.to_vec()
}

impl Mesh {
    pub fn read(file: &[u8], groups: &[&str]) -> Result<Mesh, String> {
        Mesh::read_from(file, groups).ok_or_else(|| NOT.into())
    }

    fn read_from(file: &[u8], groups: &[&str]) -> Option<Mesh> {
        let packed = Packed::read(file)?;
        const TABLES: [&str; 7] = ["expression_basis", "vertex_identity_basis", "template_vertex_positions", "triangles", "mirror_indices", "vertex_group_names", "vertex_groups"];
        // The two large ones are most of the work: each on a thread of its own.
        let mut read = each(3, |n| match n { 0 | 1 => vec![packed.table(TABLES[n])], _ => TABLES[2..].iter().map(|name| packed.table(name)).collect() }).into_iter().flatten();
        let mut next = || read.next().flatten();
        let ((look, look_sides), (bones, bone_sides), (places, _), (triangles, _), (mirror, _), (names, name_sides), (within, _)) = (next()?, next()?, next()?, next()?, next()?, next()?, next()?);
        let whole = |bytes: &[u8]| bytes.as_chunks::<4>().0.iter().map(|b| u32::from_le_bytes(*b) as usize).collect::<Vec<_>>();
        let (places, mirror) = (threes(&places), whole(&mirror));
        let count = places.len();
        let triangles = whole(&triangles).as_chunks::<3>().0.to_vec();
        let fits = |sides: &[usize], bytes: &[u8]| sides[1..] == [count, 3] && bytes.len() == sides.iter().product::<usize>() * 4;
        if count == 0 || !fits(&look_sides, &look) || !fits(&bone_sides, &bones) || bone_sides[0] != BONES || mirror.len() != count || mirror.iter().chain(triangles.iter().flatten()).any(|&v| v >= count) {
            return None;
        }
        // A name is a row of signs of four bytes each, filled up with zeros.
        let names: Vec<String> = names.chunks(names.len() / (*name_sides.first()?).max(1)).map(|name| whole(name).into_iter().filter(|c| *c != 0).filter_map(|c| char::from_u32(c as u32)).collect()).collect();
        let within: Vec<f32> = floats(&within).collect();
        let mut parts = vec![0u32; count];
        for (bit, name) in groups.iter().enumerate() {
            let row = names.iter().position(|n| n == name)?;
            within.get(row * count..(row + 1) * count)?.iter().zip(&mut parts).filter(|(much, _)| **much > 0.5).for_each(|(_, part)| *part |= 1 << bit);
        }
        Some(Mesh { places, triangles, mirror, parts, ways: [bones, look] })
    }

    fn each_way(&self) -> impl Iterator<Item = &[u8]> {
        self.ways.iter().flat_map(|all| all.chunks_exact(self.places.len() * 12))
    }

    /// How these vertices move with each of the ways a head can differ.
    pub fn moves(&self, of: &[usize]) -> Vec<Vec<[f32; 3]>> {
        self.each_way().map(|way| of.iter().map(|&v| std::array::from_fn(|c| floats(&way[(v * 3 + c) * 4..][..4]).next().unwrap_or(0.0))).collect()).collect()
    }

    /// Where the vertices are with so much of every move.
    pub fn moved(&self, much: &[f32]) -> Vec<[f32; 3]> {
        let mut out = self.places.clone();
        for (way, much) in self.each_way().zip(much) {
            out.as_flattened_mut().iter_mut().zip(floats(way)).for_each(|(v, by)| *v += much * by);
        }
        out
    }
}

/// So many of the moves are the bones; the others are its look.
pub const BONES: usize = 253;
