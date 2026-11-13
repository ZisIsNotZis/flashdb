//! Bounded external sorting for physical representations. Temp runs have framed
//! CRCs; four-way carry merges keep both open files and run metadata bounded.
use crate::crc::crc32c;
use std::fs::{File, OpenOptions};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

const IO_BUFFER: usize = 4096;
const FAN_IN: usize = 4;
const MAX_LEVELS: usize = 64;
const ENTRY_CHARGE: usize = 128;
static NEXT: AtomicU64 = AtomicU64::new(0);
type Entry = (Vec<u8>, Vec<u8>);

fn invalid(message: &'static str) -> io::Error { io::Error::new(io::ErrorKind::InvalidData,message) }

#[derive(Clone,Debug,Default,serde::Serialize)]
pub(crate) struct SortStats {
    pub rows: u64,
    pub spill_runs: u64,
    pub merges: u64,
    pub bytes_written: u64,
    pub peak_chunk_charge: usize,
    pub peak_open_inputs: usize,
    pub budget_bytes: usize,
}

struct TempSpace { directory: PathBuf, next: AtomicU64 }
impl TempSpace {
    fn path(&self,id:u64)->PathBuf { self.directory.join(format!("run-{id}.tmp")) }
    fn allocate(self:&Arc<Self>)->io::Result<(Run,BufWriter<File>)> {
        let id=self.next.fetch_add(1,Ordering::Relaxed);
        if id==u64::MAX { return Err(invalid("sort run identifiers exhausted")); }
        let file=OpenOptions::new().write(true).create_new(true).open(self.path(id))?;
        let run=Run{space:self.clone(),id,count:0,max_entry:0,bytes:0};
        Ok((run,BufWriter::with_capacity(IO_BUFFER,file)))
    }
}
impl Drop for TempSpace {
    fn drop(&mut self) {
        // Only remove the fresh, exclusively created directory if it is empty.
        let _=std::fs::remove_dir(&self.directory);
    }
}

struct Run { space:Arc<TempSpace>,id:u64,count:u64,max_entry:usize,bytes:u64 }
impl Drop for Run {
    fn drop(&mut self) { let _=std::fs::remove_file(self.space.path(self.id)); }
}

pub(crate) struct SortedRun { reader: RunReader }
impl Iterator for SortedRun {
    type Item=io::Result<Entry>;
    fn next(&mut self)->Option<Self::Item> { self.reader.next() }
}

struct RunReader { file:Option<BufReader<File>>, run:Run, remaining:u64, done:bool }
impl RunReader {
    fn new(run:Run)->io::Result<Self> {
        let file=File::open(run.space.path(run.id))?;
        let remaining=run.count;
        Ok(Self{file:Some(BufReader::with_capacity(IO_BUFFER,file)),run,remaining,done:false})
    }
}
impl Drop for RunReader {
    fn drop(&mut self) { drop(self.file.take()); }
}
impl Iterator for RunReader {
    type Item=io::Result<Entry>;
    fn next(&mut self)->Option<Self::Item> {
        if self.done { return None; }
        if self.remaining==0 {
            self.done=true;
            let mut byte=[0];
            return match self.file.as_mut().unwrap().read(&mut byte) {
                Ok(0)=>None, Ok(_)=>Some(Err(invalid("sort run has trailing bytes"))), Err(error)=>Some(Err(error))
            };
        }
        let result=(|| {
            let input=self.file.as_mut().unwrap();
            let mut header=[0u8;12];
            input.read_exact(&mut header)?;
            let key_len=u32::from_le_bytes(header[..4].try_into().unwrap()) as usize;
            let value_len=u32::from_le_bytes(header[4..8].try_into().unwrap()) as usize;
            let payload=key_len.checked_add(value_len).ok_or_else(||invalid("sort frame length overflow"))?;
            if key_len==0 || payload>self.run.max_entry { return Err(invalid("sort frame exceeds its recorded bound")); }
            let mut bytes=vec![0u8;8+payload];
            bytes[..8].copy_from_slice(&header[..8]);
            input.read_exact(&mut bytes[8..])?;
            if crc32c(&bytes)!=u32::from_le_bytes(header[8..].try_into().unwrap()) { return Err(invalid("sort frame CRC mismatch")); }
            Ok((bytes[8..8+key_len].to_vec(),bytes[8+key_len..].to_vec()))
        })();
        self.remaining-=1;
        if result.is_err() { self.done=true; }
        Some(result)
    }
}

fn write_entry(out:&mut impl Write,run:&mut Run,key:&[u8],value:&[u8])->io::Result<()> {
    let key_len=u32::try_from(key.len()).map_err(|_|invalid("sort key too large"))?;
    let value_len=u32::try_from(value.len()).map_err(|_|invalid("sort value too large"))?;
    let mut bytes=Vec::with_capacity(8+key.len()+value.len());
    bytes.extend_from_slice(&key_len.to_le_bytes());
    bytes.extend_from_slice(&value_len.to_le_bytes());
    bytes.extend_from_slice(key);bytes.extend_from_slice(value);
    out.write_all(&bytes[..8])?;
    out.write_all(&crc32c(&bytes).to_le_bytes())?;
    out.write_all(&bytes[8..])?;
    run.count=run.count.checked_add(1).ok_or_else(||invalid("sort record count overflow"))?;
    run.max_entry=run.max_entry.max(key.len()+value.len());
    run.bytes=run.bytes.checked_add(12+key.len() as u64+value.len() as u64).ok_or_else(||invalid("sort byte count overflow"))?;
    Ok(())
}

pub(crate) struct ExternalSort {
    space:Arc<TempSpace>,
    chunk:Vec<Entry>,
    charge:usize,
    budget:usize,
    levels:Vec<Vec<Run>>,
    stats:SortStats,
}

impl ExternalSort {
    pub fn new(parent:&Path,budget:usize)->io::Result<Self> {
        if budget<128*1024 { return Err(invalid("external sort needs at least 128 KiB")); }
        let parent=std::fs::canonicalize(parent)?;
        let directory=loop {
            let path=parent.join(format!(".sort-{}-{}",std::process::id(),NEXT.fetch_add(1,Ordering::Relaxed)));
            match std::fs::create_dir(&path) {
                Ok(())=>break path,
                Err(error) if error.kind()==io::ErrorKind::AlreadyExists=>continue,
                Err(error)=>return Err(error),
            }
        };
        Ok(Self{space:Arc::new(TempSpace{directory,next:AtomicU64::new(0)}),chunk:Vec::new(),charge:0,budget,levels:Vec::new(),stats:SortStats{budget_bytes:budget,..Default::default()}})
    }

    pub fn push(&mut self,key:Vec<u8>,value:Vec<u8>)->io::Result<()> {
        let payload=key.capacity().checked_add(value.capacity()).ok_or_else(||invalid("sort input size overflow"))?;
        if key.is_empty() || payload>self.budget/8 { return Err(invalid("sort record exceeds one eighth of its memory budget")); }
        let charge=payload+ENTRY_CHARGE;
        if self.charge+charge>self.budget/2 { self.spill()?; }
        self.charge+=charge;
        self.stats.peak_chunk_charge=self.stats.peak_chunk_charge.max(self.charge);
        self.stats.rows+=1;
        self.chunk.push((key,value));
        Ok(())
    }

    fn spill(&mut self)->io::Result<()> {
        if self.chunk.is_empty() { return Ok(()); }
        self.chunk.sort_unstable_by(|left,right|left.0.cmp(&right.0));
        let (mut run,mut out)=self.space.allocate()?;
        for (key,value) in self.chunk.drain(..) { write_entry(&mut out,&mut run,&key,&value)?; }
        out.flush()?;drop(out);
        self.charge=0;
        self.stats.spill_runs+=1;
        self.stats.bytes_written+=run.bytes;
        self.carry(run,0)
    }

    fn carry(&mut self,mut run:Run,mut level:usize)->io::Result<()> {
        loop {
            if level>=MAX_LEVELS { return Err(invalid("external sort exceeds maximum depth")); }
            if self.levels.len()<=level { self.levels.push(Vec::new()); }
            self.levels[level].push(run);
            if self.levels[level].len()<FAN_IN { return Ok(()); }
            let inputs=std::mem::take(&mut self.levels[level]);
            run=self.merge(inputs)?;
            level+=1;
        }
    }

    fn merge(&mut self,runs:Vec<Run>)->io::Result<Run> {
        if runs.len()>FAN_IN { return Err(invalid("external sort merge fan-in exceeded")); }
        self.stats.peak_open_inputs=self.stats.peak_open_inputs.max(runs.len());
        let mut readers=runs.into_iter().map(RunReader::new).collect::<io::Result<Vec<_>>>()?;
        let mut heads=readers.iter_mut().map(|reader|reader.next().transpose()).collect::<io::Result<Vec<_>>>()?;
        let (mut run,mut out)=self.space.allocate()?;
        loop {
            let next=heads.iter().enumerate().filter_map(|(index,entry)|entry.as_ref().map(|entry|(index,&entry.0))).min_by(|left,right|left.1.cmp(right.1)).map(|(index,_)|index);
            let Some(index)=next else { break; };
            let (key,value)=heads[index].take().unwrap();
            write_entry(&mut out,&mut run,&key,&value)?;
            heads[index]=readers[index].next().transpose()?;
        }
        out.flush()?;drop(out);
        self.stats.merges+=1;
        self.stats.bytes_written+=run.bytes;
        Ok(run)
    }

    pub fn finish(mut self)->io::Result<(SortedRun,SortStats)> {
        self.spill()?;
        let mut pending:Vec<Run>=self.levels.iter_mut().flat_map(std::mem::take).collect();
        if pending.is_empty() {
            let (run,mut output)=self.space.allocate()?;output.flush()?;drop(output);pending.push(run);
        }
        while pending.len()>1 {
            let mut merged=Vec::new();
            let mut inputs=pending.into_iter();
            loop {
                let group:Vec<_>=inputs.by_ref().take(FAN_IN).collect();
                if group.is_empty() { break; }
                merged.push(if group.len()==1 { group.into_iter().next().unwrap() } else { self.merge(group)? });
            }
            pending=merged;
        }
        Ok((SortedRun{reader:RunReader::new(pending.pop().unwrap())?},self.stats))
    }
}
