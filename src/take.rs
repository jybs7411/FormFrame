use crate::{R, fail, json::*, math::*, model::*};
use std::path::Path;
struct ComparisonRig {
    model: Model,
    bones: Vec<Option<(usize, M)>>,
    morphs: Vec<(usize, usize, Vec<f64>)>,
}
pub struct Take {
    pub clip: Clip,
    external: Option<std::sync::Arc<ComparisonRig>>,
}
fn inverse(m: M) -> M {
    M(
        [
            m.inv_dir(V(1., 0., 0.)),
            m.inv_dir(V::Y),
            m.inv_dir(V(0., 0., 1.)),
        ],
        m.inv_dir(-m.1),
    )
}
impl Take {
    pub fn world(&self, m: &Model, t: f64) -> crate::model::World {
        if let Some(ext) = &self.external {
            let rig = &ext.model;
            let source = rig.world(&self.clip.pose(rig, t));
            let mut w = m.world(&m.rest);
            for &i in &m.order {
                if let Some((j, c)) = ext.bones[i] {
                    w[i] = source[j].mul(c)
                } else if let Some(p) = m.parent[i] {
                    w[i] = w[p].mul(m.rest[i].mat())
                }
            }
            for (dst, src, defaults) in &ext.morphs {
                w.morph.insert(*dst, self.clip.weights(*src, t, defaults));
            }
            w
        } else {
            self.clip.world(m, t)
        }
    }
}
impl Take {
    pub fn many(m: &Model, items: &[J], model_path: &Path) -> R<Vec<Self>> {
        let original = model_path.canonicalize()?;
        let mut groups: std::collections::BTreeMap<Option<std::path::PathBuf>, Vec<(usize, &J)>> =
            Default::default();
        for (i, item) in items.iter().enumerate() {
            let path = item["model"]
                .s()
                .ok()
                .map(|s| Path::new(s).canonicalize())
                .transpose()?
                .filter(|p| p != &original);
            groups.entry(path).or_default().push((i, item));
        }
        let mut takes = vec![];
        for (path, group) in groups {
            let mut foreign = path.as_deref().map(Model::rig).transpose()?;
            let mut loaded = vec![];
            for (i, item) in group {
                let name = item.s().or_else(|_| item["clip"].s())?;
                loaded.push((i, foreign.as_ref().unwrap_or(m).clip(name)?));
            }
            let bind = if let Some(mut foreign) = foreign.take() {
                let source = foreign.world(&foreign.rest);
                let base = m.world(&m.rest);
                let mut map = vec![None; m.names.len()];
                let same_tree = m.names == foreign.names && m.parent == foreign.parent;
                for (i, n) in m.names.iter().enumerate() {
                    if same_tree {
                        map[i] = Some((i, inverse(source[i]).mul(base[i])))
                    } else if !n.is_empty() {
                        if let Ok(k) = foreign.id(n) {
                            map[i] = Some((k, inverse(source[k]).mul(base[i])))
                        }
                    }
                }
                if m.meshes
                    .iter()
                    .flat_map(|p| &p.binds)
                    .any(|(i, _)| map[*i].is_none())
                {
                    return fail("comparison skeleton missing a skinned bone");
                }
                let mut morphs = vec![];
                for mesh in &m.meshes {
                    if mesh.targets.is_empty() || morphs.iter().any(|(id, _, _)| *id == mesh.node) {
                        continue;
                    }
                    if let Some((id, _)) = map[mesh.node]
                        && foreign.doc["nodes"].items()?[id]["mesh"] != J::Null
                    {
                        let defaults = foreign.morph_defaults(id)?;
                        if defaults.len() == mesh.targets.len() {
                            morphs.push((mesh.node, id, defaults));
                        }
                    }
                }
                foreign.doc = J::Null;
                foreign.bin = vec![];
                Some(std::sync::Arc::new(ComparisonRig {
                    model: foreign,
                    bones: map,
                    morphs,
                }))
            } else {
                None
            };
            for (i, clip) in loaded {
                takes.push((
                    i,
                    Self {
                        clip,
                        external: bind.clone(),
                    },
                ))
            }
        }
        takes.sort_by_key(|t| t.0);
        Ok(takes.into_iter().map(|(_, t)| t).collect())
    }
}
