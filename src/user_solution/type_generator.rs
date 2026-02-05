use std::marker::PhantomData;

use rand::{
    Rng,
    distr::{Alphanumeric, SampleString}
};

use crate::{
    type_generator::{RANGE_SIZE, TypeGenerator},
    types::{DatabaseKey, RandomNestedStructure, StoredType}
};

pub struct CandidateTypeGen;

#[inline]
fn leak_string(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

impl<'a> TypeGenerator<'a> for CandidateTypeGen {
    type Data = StoredType<'static>;
    type InitArgs = u8;
    type Key = DatabaseKey<'static>;

    fn new(_: Self::InitArgs) -> Self {
        CandidateTypeGen
    }

    fn args() -> Self::InitArgs {
        1
    }

    fn generate_key(&mut self) -> Self::Key {
        let mut rng = rand::rng();
        let string_size = rng.random_range(RANGE_SIZE);
        let e = leak_string(Alphanumeric.sample_string(&mut rng, string_size));

        let string_size = rng.random_range(RANGE_SIZE);
        let stored_type = leak_string(Alphanumeric.sample_string(&mut rng, string_size));

        DatabaseKey { e, stored_type, _p: PhantomData }
    }

    fn generate_data(&mut self) -> Self::Data {
        let mut rng = rand::rng();
        let string_size = rng.random_range(RANGE_SIZE);
        let entry = leak_string(Alphanumeric.sample_string(&mut rng, string_size));

        let data_vec: Vec<RandomNestedStructure<'static>> = (0usize..rng.random_range(RANGE_SIZE))
            .map(|_| RandomNestedStructure {
                val:   {
                    let string_size = rng.random_range(RANGE_SIZE);
                    leak_string(Alphanumeric.sample_string(&mut rng, string_size))
                },
                score: rng.random(),
                _p:    PhantomData
            })
            .collect();

        StoredType { entry, one: rng.random(), data: Box::leak(data_vec.into_boxed_slice()) }
    }
}
