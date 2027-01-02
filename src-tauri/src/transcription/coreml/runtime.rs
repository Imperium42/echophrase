// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

//! The Core ML calls, behind a small safe surface.
//!
//! Everything `unsafe` in the Core ML engines is in this file. The engines
//! see four things: [`Model`] (load a compiled `.mlmodelc`, run a
//! prediction), [`Array`] (an `MLMultiArray`), [`Outputs`] (what a prediction
//! returned) and [`autorelease_pool`].
//!
//! Rules this file keeps:
//!
//! - Core ML failures come back as `Err`, never as a panic: a panic inside a
//!   block called from Objective-C would abort the process.
//! - A pointer handed to a block is used only inside that block, and every
//!   copy is bounds-checked against the size Core ML reports.
//! - Outputs are read through their strides. Core ML does not promise a
//!   contiguous buffer.
//!
//! What it cannot guard: an Objective-C exception thrown inside Core ML
//! (a programmer error such as a wrong input name raises `NSError`, but an
//! internal `NSException` would still abort; `objc2`'s exception catching is
//! not enabled in this build).

use std::cell::Cell;
use std::ffi::c_void;
use std::path::Path;
use std::ptr::NonNull;

use anyhow::{Result, anyhow, bail};
use block2::RcBlock;
use objc2::AnyThread;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2_core_ml::{
    MLComputeUnits, MLDictionaryFeatureProvider, MLFeatureProvider, MLFeatureValue, MLModel,
    MLModelConfiguration, MLMultiArray, MLMultiArrayDataType,
};
use objc2_foundation::{
    NSArray, NSDictionary, NSNumber, NSOperatingSystemVersion, NSProcessInfo, NSString, NSURL,
};

/// Where Core ML may run a model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::transcription) enum ComputeUnits {
    /// CPU only.
    Cpu,
    /// CPU + GPU.
    Gpu,
    /// CPU + Neural Engine.
    NeuralEngine,
}

/// Run `f` inside an autorelease pool. Rust threads have none, and Core ML
/// autoreleases the objects each prediction returns, so without a pool they
/// would pile up for the life of the thread.
pub(in crate::transcription) fn autorelease_pool<R>(f: impl FnOnce() -> R) -> R {
    objc2::rc::autoreleasepool(|_| f())
}

/// Whether this macOS can load the model files (they are Core ML
/// specification 8: macOS 14.0 and later).
pub(in crate::transcription) fn os_can_load_models() -> bool {
    NSProcessInfo::processInfo().isOperatingSystemAtLeastVersion(NSOperatingSystemVersion {
        majorVersion: 14,
        minorVersion: 0,
        patchVersion: 0,
    })
}

/// A loaded Core ML model.
pub(in crate::transcription) struct Model {
    model: Retained<MLModel>,
    name: String,
}

// SAFETY: Apple documents `MLModel` as usable from any thread, one thread or
// queue at a time ("Use an MLModel instance on one thread or one dispatch
// queue at a time"). It has no thread affinity, so moving it to another
// thread is sound. It is deliberately NOT `Sync`: `predict` takes `&self`,
// and the engine that owns the models takes `&mut self` for every
// transcription, so two predictions on one model can never overlap.
unsafe impl Send for Model {}

impl Model {
    /// Load a compiled model directory (`Name.mlmodelc`) synchronously.
    pub(in crate::transcription) fn load(path: &Path, units: ComputeUnits) -> Result<Self> {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        if !path.is_dir() {
            bail!("Core ML model not found: {}", path.display());
        }
        let path_str = path
            .to_str()
            .ok_or_else(|| anyhow!("Core ML model path is not UTF-8: {}", path.display()))?;
        let units = match units {
            ComputeUnits::Cpu => MLComputeUnits::CPUOnly,
            ComputeUnits::Gpu => MLComputeUnits::CPUAndGPU,
            ComputeUnits::NeuralEngine => MLComputeUnits::CPUAndNeuralEngine,
        };
        let url = NSURL::fileURLWithPath_isDirectory(&NSString::from_str(path_str), true);
        // SAFETY: plain Objective-C calls on objects created here, with
        // arguments of the declared types. The load is synchronous and
        // reports failure through the returned NSError.
        let loaded = unsafe {
            let config = MLModelConfiguration::new();
            config.setComputeUnits(units);
            config.setAllowLowPrecisionAccumulationOnGPU(true);
            MLModel::modelWithContentsOfURL_configuration_error(&url, &config)
        };
        match loaded {
            Ok(model) => Ok(Self { model, name }),
            Err(error) => Err(anyhow!(
                "Core ML could not load {name}: {}",
                error.localizedDescription()
            )),
        }
    }

    /// Run one prediction. `inputs` are (input name, array) pairs.
    pub(in crate::transcription) fn predict(
        &self,
        inputs: &[(&str, &Array)],
    ) -> Result<Outputs<'_>> {
        let keys: Vec<Retained<NSString>> = inputs
            .iter()
            .map(|(name, _)| NSString::from_str(name))
            .collect();
        // SAFETY: wrapping a live MLMultiArray in a feature value retains it.
        let values: Vec<Retained<MLFeatureValue>> = inputs
            .iter()
            .map(|(_, array)| unsafe { MLFeatureValue::featureValueWithMultiArray(&array.raw) })
            .collect();
        let key_refs: Vec<&NSString> = keys.iter().map(|key| &**key).collect();
        let value_refs: Vec<&AnyObject> = values
            .iter()
            .map(|value| -> &AnyObject { value.as_ref() })
            .collect();
        let dictionary = NSDictionary::<NSString, AnyObject>::from_slices(&key_refs, &value_refs);

        // SAFETY: the dictionary maps NSString to MLFeatureValue, which is
        // what the initializer requires of its `id` values. The provider and
        // every array in it outlive the synchronous prediction call. Failures
        // are reported through the returned NSError.
        let result = unsafe {
            let provider = MLDictionaryFeatureProvider::initWithDictionary_error(
                MLDictionaryFeatureProvider::alloc(),
                &dictionary,
            )
            .map_err(|error| {
                anyhow!(
                    "Core ML rejected the inputs of {}: {}",
                    self.name,
                    error.localizedDescription()
                )
            })?;
            self.model
                .predictionFromFeatures_error(ProtocolObject::from_ref(&*provider))
        };
        match result {
            Ok(outputs) => Ok(Outputs {
                raw: outputs,
                model: &self.name,
            }),
            Err(error) => Err(anyhow!(
                "Core ML prediction failed in {}: {}",
                self.name,
                error.localizedDescription()
            )),
        }
    }
}

/// What one prediction returned.
pub(in crate::transcription) struct Outputs<'m> {
    raw: Retained<ProtocolObject<dyn MLFeatureProvider>>,
    model: &'m str,
}

impl Outputs<'_> {
    /// The named output array. It is NOT copied: handing it straight back as
    /// the next prediction's input costs nothing.
    pub(in crate::transcription) fn array(&self, name: &str) -> Result<Array> {
        // SAFETY: a plain lookup on the live provider; both calls return
        // retained objects or nil.
        let array = unsafe {
            self.raw
                .featureValueForName(&NSString::from_str(name))
                .and_then(|value| value.multiArrayValue())
        };
        match array {
            Some(raw) => Ok(Array { raw, owned_len: 0 }),
            None => bail!("{} returned no array named {name:?}", self.model),
        }
    }

    /// First element of the named output, as an integer.
    pub(in crate::transcription) fn scalar_i32(&self, name: &str) -> Result<i32> {
        Ok(self.first_number(name)?.as_i32())
    }

    /// First element of the named output, as a float.
    pub(in crate::transcription) fn scalar_f32(&self, name: &str) -> Result<f32> {
        Ok(self.first_number(name)?.as_f32())
    }

    fn first_number(&self, name: &str) -> Result<Retained<NSNumber>> {
        let array = self.array(name)?;
        // SAFETY: `count` is a plain property read; index 0 is read only
        // after checking the array is not empty (an out-of-range subscript
        // would raise an Objective-C exception).
        unsafe {
            if array.raw.count() < 1 {
                bail!("{} returned an empty {name:?}", self.model);
            }
            Ok(array.raw.objectAtIndexedSubscript(0))
        }
    }
}

/// An `MLMultiArray`: either one this module allocated (contiguous, writable
/// through the `write` and `set` methods) or a model output
/// (read-only here, arbitrary strides).
pub(in crate::transcription) struct Array {
    raw: Retained<MLMultiArray>,
    /// Element count for arrays allocated here; 0 for model outputs, which
    /// this module never writes to.
    owned_len: usize,
}

// SAFETY: an `MLMultiArray` is a reference-counted buffer with no thread
// affinity. Each array is owned by one engine and used by one thread at a
// time (the engine's `&mut self`), so moving it between threads is sound. It
// is not `Sync`.
unsafe impl Send for Array {}

impl Array {
    fn allocate(dims: &[usize], kind: MLMultiArrayDataType) -> Result<Self> {
        let numbers: Vec<Retained<NSNumber>> = dims
            .iter()
            .map(|&dim| NSNumber::new_isize(dim as isize))
            .collect();
        let shape = NSArray::from_retained_slice(&numbers);
        // SAFETY: a plain allocation with a shape of NSNumbers; failure is
        // reported through the returned NSError.
        let raw = unsafe {
            MLMultiArray::initWithShape_dataType_error(MLMultiArray::alloc(), &shape, kind)
        }
        .map_err(|error| {
            anyhow!(
                "Core ML could not allocate an array of shape {dims:?}: {}",
                error.localizedDescription()
            )
        })?;
        Ok(Self {
            raw,
            owned_len: dims.iter().product(),
        })
    }

    /// A new Float32 array of the given shape, filled with zeros.
    pub(in crate::transcription) fn zeros_f32(dims: &[usize]) -> Result<Self> {
        let array = Self::allocate(dims, MLMultiArrayDataType::Float32)?;
        array.write_f32(&vec![0.0; array.owned_len])?;
        Ok(array)
    }

    /// A new Int32 array of the given shape holding `values`.
    pub(in crate::transcription) fn from_i32(dims: &[usize], values: &[i32]) -> Result<Self> {
        let array = Self::allocate(dims, MLMultiArrayDataType::Int32)?;
        array.write_i32(values)?;
        Ok(array)
    }

    /// A new Float16 array of the given shape holding `bits`, the raw Float16
    /// bit patterns (Rust has no stable `f16`).
    pub(in crate::transcription) fn from_f16_bits(dims: &[usize], bits: &[u16]) -> Result<Self> {
        let array = Self::allocate(dims, MLMultiArrayDataType::Float16)?;
        array.write(MLMultiArrayDataType::Float16, bits)?;
        Ok(array)
    }

    /// Overwrite one element, by its row-major index. Only for arrays allocated
    /// by this module.
    pub(in crate::transcription) fn set_f16_bits(&self, index: usize, bits: u16) -> Result<()> {
        self.write_at(MLMultiArrayDataType::Float16, index, &[bits])
    }

    /// Overwrite the whole array. Only for arrays allocated by this module.
    pub(in crate::transcription) fn write_f32(&self, data: &[f32]) -> Result<()> {
        self.write(MLMultiArrayDataType::Float32, data)
    }

    /// Overwrite the whole array. Only for arrays allocated by this module.
    pub(in crate::transcription) fn write_i32(&self, data: &[i32]) -> Result<()> {
        self.write(MLMultiArrayDataType::Int32, data)
    }

    /// Copy `data` over the array's whole buffer.
    fn write<T: Copy>(&self, kind: MLMultiArrayDataType, data: &[T]) -> Result<()> {
        if self.owned_len == 0 || data.len() != self.owned_len {
            bail!(
                "array write of {} elements into an array of {} owned elements",
                data.len(),
                self.owned_len
            );
        }
        self.write_at(kind, 0, data)
    }

    /// Copy `data` into the array's buffer from element `start`. `T` is the Rust
    /// type of `kind`'s elements: `f32`, `i32`, or `u16` for Float16 bits (any
    /// bit pattern is valid for all three).
    fn write_at<T: Copy>(
        &self,
        kind: MLMultiArrayDataType,
        start: usize,
        data: &[T],
    ) -> Result<()> {
        if start + data.len() > self.owned_len {
            bail!(
                "array write of {} elements at {start} into an array of {} owned elements",
                data.len(),
                self.owned_len
            );
        }
        // SAFETY: a plain property read.
        if unsafe { self.raw.dataType() } != kind {
            bail!("array write with the wrong element type");
        }
        let bytes = std::mem::size_of_val(data);
        let offset = start * std::mem::size_of::<T>();
        let source = data.as_ptr().cast::<u8>();
        let copied = Cell::new(false);
        let block = RcBlock::new(
            |buffer: NonNull<c_void>, size: isize, _strides: NonNull<NSArray<NSNumber>>| {
                if size >= 0 && size as usize >= offset + bytes {
                    // SAFETY: `buffer` is valid for `size` bytes for the
                    // duration of this block and `size >= offset + bytes`;
                    // `source` is valid for `bytes` (it is `data`, borrowed for the whole
                    // call); the two cannot overlap (one is Core ML's buffer,
                    // the other a Rust slice). The flat copy is the logical
                    // layout because the array was allocated by
                    // `initWithShape:dataType:`, which is first-major
                    // contiguous, and model outputs are refused above.
                    unsafe {
                        std::ptr::copy_nonoverlapping(
                            source,
                            buffer.as_ptr().cast::<u8>().add(offset),
                            bytes,
                        );
                    }
                    copied.set(true);
                }
            },
        );
        // SAFETY: the block is called synchronously, before this returns, so
        // its borrows of `data` and `copied` are live while it runs.
        unsafe { self.raw.getMutableBytesWithHandler(&block) };
        if !copied.get() {
            bail!("Core ML gave a smaller buffer than the array's shape needs");
        }
        Ok(())
    }

    /// The array's shape.
    pub(in crate::transcription) fn shape(&self) -> Vec<usize> {
        // SAFETY: a plain property read returning an NSArray of NSNumber.
        let shape = unsafe { self.raw.shape() };
        shape
            .to_vec()
            .iter()
            .map(|dim| dim.as_isize().max(0) as usize)
            .collect()
    }

    /// The whole array as Float32 in logical (row-major) order, with its
    /// shape. Reads through the strides Core ML reports.
    pub(in crate::transcription) fn read_f32(&self) -> Result<(Vec<f32>, Vec<usize>)> {
        self.read(MLMultiArrayDataType::Float32)
    }

    /// The same for a Float16 array, as raw Float16 bit patterns.
    pub(in crate::transcription) fn read_f16_bits(&self) -> Result<(Vec<u16>, Vec<usize>)> {
        self.read(MLMultiArrayDataType::Float16)
    }

    /// The whole array in logical order. `T` is the Rust type of `kind`'s
    /// elements: `f32`, or `u16` for Float16 bits (any bit pattern is valid
    /// for both).
    fn read<T: Copy + Default>(
        &self,
        expected: MLMultiArrayDataType,
    ) -> Result<(Vec<T>, Vec<usize>)> {
        // SAFETY: plain property reads.
        let (kind, strides) = unsafe { (self.raw.dataType(), self.raw.strides()) };
        if kind != expected {
            bail!(
                "expected an array of data type {} from Core ML, got {}",
                expected.0,
                kind.0
            );
        }
        let dims = self.shape();
        let strides: Vec<usize> = strides
            .to_vec()
            .iter()
            .map(|stride| stride.as_isize().max(0) as usize)
            .collect();
        if dims.is_empty() || strides.len() != dims.len() {
            bail!("Core ML array has shape {dims:?} but strides {strides:?}");
        }
        let total: usize = dims.iter().product();
        let mut values = vec![T::default(); total];
        if total == 0 {
            return Ok((values, dims));
        }
        // Highest element offset any index can reach; the read is in bounds
        // when the buffer holds that element.
        let last_offset: usize = dims.iter().zip(&strides).map(|(d, s)| (d - 1) * s).sum();
        let needed_bytes = (last_offset + 1) * std::mem::size_of::<T>();

        let (inner_len, inner_stride) = (dims[dims.len() - 1], strides[strides.len() - 1]);
        let (outer_dims, outer_strides) = (&dims[..dims.len() - 1], &strides[..strides.len() - 1]);
        let destination = values.as_mut_ptr();
        let copied = Cell::new(false);
        let block = RcBlock::new(|buffer: NonNull<c_void>, size: isize| {
            if size < 0 || (size as usize) < needed_bytes {
                return;
            }
            let source = buffer.as_ptr().cast::<T>().cast_const();
            let mut index = vec![0usize; outer_dims.len()];
            let mut slot = 0usize;
            while slot < total {
                let base: usize = index.iter().zip(outer_strides).map(|(i, s)| i * s).sum();
                if inner_stride == 1 {
                    // SAFETY: the `inner_len` elements from `base` end at or
                    // before `last_offset`, inside the buffer (checked
                    // against `size` above); `slot + inner_len <= total`
                    // because `total` is a multiple of `inner_len`. A byte
                    // copy has no alignment requirement, and the buffer and
                    // `values` are separate allocations. The data type was
                    // checked to be the one `T` stands for.
                    unsafe {
                        std::ptr::copy_nonoverlapping(
                            source.add(base).cast::<u8>(),
                            destination.add(slot).cast::<u8>(),
                            inner_len * std::mem::size_of::<T>(),
                        );
                    }
                } else {
                    for inner in 0..inner_len {
                        // SAFETY: `base + inner * inner_stride <= last_offset`,
                        // and the buffer holds `last_offset + 1` elements
                        // (checked against `size` above), so the read is in
                        // bounds. `slot + inner < total`, the length of
                        // `values`, which nothing else touches while this
                        // block runs.
                        unsafe {
                            *destination.add(slot + inner) =
                                source.add(base + inner * inner_stride).read_unaligned();
                        }
                    }
                }
                slot += inner_len;
                for axis in (0..index.len()).rev() {
                    index[axis] += 1;
                    if index[axis] < outer_dims[axis] {
                        break;
                    }
                    index[axis] = 0;
                }
            }
            copied.set(true);
        });
        // SAFETY: the block is called synchronously, before this returns, so
        // its borrows (`values` through `destination`, `dims`, `strides`,
        // `copied`) are live while it runs. The buffer pointer is not kept.
        unsafe { self.raw.getBytesWithHandler(&block) };
        drop(block);
        if !copied.get() {
            bail!("Core ML gave a smaller buffer than the array's shape {dims:?} needs");
        }
        Ok((values, dims))
    }
}
