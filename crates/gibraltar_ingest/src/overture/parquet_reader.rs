//! Bounding-box pruned GeoParquet row-group reader and Arrow record extractor for Overture Maps.

use arrow_array::{
    Array, BinaryArray, BinaryViewArray, Float32Array, Float64Array, Int32Array, Int64Array,
    LargeBinaryArray, LargeListArray, LargeStringArray, ListArray, RecordBatch, StringArray,
    StringViewArray, StructArray,
};
use futures::TryStreamExt;
use gibraltar_core::coords::CoordinateFrame;
use parquet::arrow::ProjectionMask;
use parquet::arrow::async_reader::{AsyncFileReader, ParquetRecordBatchStreamBuilder};
use parquet::file::statistics::Statistics;
use reqwest::Client;
use tracing::debug;

use crate::error::{IngestError, IngestResult};
use crate::model::{OvertureFeatureRecord, OvertureSourceRef, Wgs84Bbox};
use crate::overture::http_reader::HttpRangeParquetReader;
use crate::overture::wkb_decode::decode_wkb_to_local;

pub(crate) async fn read_parquet_bbox(
    client: &Client,
    url: &str,
    theme: &str,
    ftype: &str,
    frame: &CoordinateFrame,
    wgs_bbox: Wgs84Bbox,
) -> IngestResult<Vec<OvertureFeatureRecord>> {
    let mut reader = HttpRangeParquetReader::open(client.clone(), url.to_owned())
        .await
        .map_err(|e| IngestError::Parquet {
            url: url.to_owned(),
            reason: e.to_string(),
        })?;

    let metadata = reader
        .get_metadata(None)
        .await
        .map_err(|e| IngestError::Parquet {
            url: url.to_owned(),
            reason: e.to_string(),
        })?;

    let matching_rgs = select_matching_row_groups(&metadata, wgs_bbox);
    debug!(
        url,
        total_rgs = metadata.num_row_groups(),
        matching_rgs = matching_rgs.len(),
        "pruned Parquet row groups via bbox statistics"
    );
    if matching_rgs.is_empty() {
        return Ok(Vec::new());
    }

    let builder = ParquetRecordBatchStreamBuilder::new(reader)
        .await
        .map_err(|e| IngestError::Parquet {
            url: url.to_owned(),
            reason: e.to_string(),
        })?;

    let arrow_schema = builder.schema().clone();
    let parquet_schema = builder.parquet_schema();

    let wanted_roots = [
        "id",
        "geometry",
        "bbox",
        "sources",
        "names",
        "class",
        "subtype",
        "height",
        "min_height",
        "num_floors",
        "roof_shape",
        "roof_color",
        "facade_color",
        "building_id",
    ];
    let root_indices: Vec<usize> = arrow_schema
        .fields()
        .iter()
        .enumerate()
        .filter(|(_, f)| wanted_roots.contains(&f.name().as_str()))
        .map(|(i, _)| i)
        .collect();

    let mask = ProjectionMask::roots(parquet_schema, root_indices);
    let mut stream = builder
        .with_row_groups(matching_rgs)
        .with_projection(mask)
        .with_batch_size(8192)
        .build()
        .map_err(|e| IngestError::Parquet {
            url: url.to_owned(),
            reason: e.to_string(),
        })?;

    let mut out = Vec::new();
    while let Some(batch) = stream.try_next().await.map_err(|e| IngestError::Parquet {
        url: url.to_owned(),
        reason: e.to_string(),
    })? {
        extract_batch_records(&batch, theme, ftype, frame, wgs_bbox, &mut out);
    }

    Ok(out)
}

fn select_matching_row_groups(
    meta: &parquet::file::metadata::ParquetMetaData,
    wgs_bbox: Wgs84Bbox,
) -> Vec<usize> {
    let schema_descr = meta.file_metadata().schema_descr();
    let mut col_xmin = None;
    let mut col_xmax = None;
    let mut col_ymin = None;
    let mut col_ymax = None;

    for (idx, col) in schema_descr.columns().iter().enumerate() {
        let parts = col.path().parts();
        if parts.len() == 2 && parts[0] == "bbox" {
            match parts[1].as_str() {
                "xmin" => col_xmin = Some(idx),
                "xmax" => col_xmax = Some(idx),
                "ymin" => col_ymin = Some(idx),
                "ymax" => col_ymax = Some(idx),
                _ => {}
            }
        }
    }

    let (Some(i_xmin), Some(i_xmax), Some(i_ymin), Some(i_ymax)) =
        (col_xmin, col_xmax, col_ymin, col_ymax)
    else {
        return (0..meta.num_row_groups()).collect();
    };

    let mut matched = Vec::new();
    for rg_idx in 0..meta.num_row_groups() {
        let rg = meta.row_group(rg_idx);
        let rg_xmin_min = stat_min_f64(rg.column(i_xmin).statistics());
        let rg_xmax_max = stat_max_f64(rg.column(i_xmax).statistics());
        let rg_ymin_min = stat_min_f64(rg.column(i_ymin).statistics());
        let rg_ymax_max = stat_max_f64(rg.column(i_ymax).statistics());

        let overlaps = match (rg_xmin_min, rg_xmax_max, rg_ymin_min, rg_ymax_max) {
            (Some(x0), Some(x1), Some(y0), Some(y1)) => {
                x0 <= wgs_bbox.east
                    && x1 >= wgs_bbox.west
                    && y0 <= wgs_bbox.north
                    && y1 >= wgs_bbox.south
            }
            _ => true,
        };
        if overlaps {
            matched.push(rg_idx);
        }
    }
    matched
}

fn stat_min_f64(stats: Option<&Statistics>) -> Option<f64> {
    match stats? {
        Statistics::Float(s) => s.min_opt().map(|&v| f64::from(v)),
        Statistics::Double(s) => s.min_opt().copied(),
        _ => None,
    }
}

fn stat_max_f64(stats: Option<&Statistics>) -> Option<f64> {
    match stats? {
        Statistics::Float(s) => s.max_opt().map(|&v| f64::from(v)),
        Statistics::Double(s) => s.max_opt().copied(),
        _ => None,
    }
}

fn extract_batch_records(
    batch: &RecordBatch,
    theme: &str,
    ftype: &str,
    frame: &CoordinateFrame,
    wgs_bbox: Wgs84Bbox,
    out: &mut Vec<OvertureFeatureRecord>,
) {
    let n = batch.num_rows();
    let Some(id_col) = batch.column_by_name("id") else {
        return;
    };
    let Some(geom_col) = batch.column_by_name("geometry") else {
        return;
    };
    let bbox_col = batch
        .column_by_name("bbox")
        .and_then(|c| c.as_any().downcast_ref::<StructArray>());
    let sources_col = batch.column_by_name("sources");
    let names_col = batch
        .column_by_name("names")
        .and_then(|c| c.as_any().downcast_ref::<StructArray>());

    let col_class = batch.column_by_name("class");
    let col_subtype = batch.column_by_name("subtype");
    let col_height = batch.column_by_name("height");
    let col_min_height = batch.column_by_name("min_height");
    let col_floors = batch.column_by_name("num_floors");
    let col_roof_shape = batch.column_by_name("roof_shape");
    let col_roof_color = batch.column_by_name("roof_color");
    let col_facade_color = batch.column_by_name("facade_color");
    let col_building_id = batch.column_by_name("building_id");

    for row in 0..n {
        if let Some(bb) = bbox_col
            && !row_bbox_intersects(bb, row, wgs_bbox)
        {
            continue;
        }
        let Some(id) = get_string_value(id_col.as_ref(), row) else {
            continue;
        };
        let Some(wkb_bytes) = get_binary_value(geom_col.as_ref(), row) else {
            continue;
        };
        let Some(geometry) = decode_wkb_to_local(wkb_bytes, frame) else {
            continue;
        };

        let name = names_col.and_then(|ns| {
            if ns.is_null(row) {
                return None;
            }
            ns.column_by_name("primary")
                .and_then(|c| get_string_value(c.as_ref(), row))
        });
        let sources = sources_col
            .map(|c| extract_sources_list(c.as_ref(), row))
            .unwrap_or_default();

        out.push(OvertureFeatureRecord {
            id,
            theme: theme.to_owned(),
            feature_type: ftype.to_owned(),
            building_id: col_building_id.and_then(|c| get_string_value(c.as_ref(), row)),
            name,
            class: col_class.and_then(|c| get_string_value(c.as_ref(), row)),
            subtype: col_subtype.and_then(|c| get_string_value(c.as_ref(), row)),
            height_m: col_height.and_then(|c| get_f64_value(c.as_ref(), row)),
            min_height_m: col_min_height.and_then(|c| get_f64_value(c.as_ref(), row)),
            num_floors: col_floors.and_then(|c| get_i32_value(c.as_ref(), row)),
            roof_shape: col_roof_shape.and_then(|c| get_string_value(c.as_ref(), row)),
            roof_color: col_roof_color.and_then(|c| get_string_value(c.as_ref(), row)),
            facade_color: col_facade_color.and_then(|c| get_string_value(c.as_ref(), row)),
            sources,
            geometry,
        });
    }
}

fn row_bbox_intersects(bb: &StructArray, row: usize, wgs_bbox: Wgs84Bbox) -> bool {
    if bb.is_null(row) {
        return true;
    }
    let xmin = bb
        .column_by_name("xmin")
        .and_then(|c| get_f64_value(c.as_ref(), row));
    let xmax = bb
        .column_by_name("xmax")
        .and_then(|c| get_f64_value(c.as_ref(), row));
    let ymin = bb
        .column_by_name("ymin")
        .and_then(|c| get_f64_value(c.as_ref(), row));
    let ymax = bb
        .column_by_name("ymax")
        .and_then(|c| get_f64_value(c.as_ref(), row));

    match (xmin, xmax, ymin, ymax) {
        (Some(x0), Some(x1), Some(y0), Some(y1)) => {
            x0 <= wgs_bbox.east
                && x1 >= wgs_bbox.west
                && y0 <= wgs_bbox.north
                && y1 >= wgs_bbox.south
        }
        _ => true,
    }
}

fn extract_sources_list(col: &dyn Array, row: usize) -> Vec<OvertureSourceRef> {
    if col.is_null(row) {
        return Vec::new();
    }
    let values = if let Some(list) = col.as_any().downcast_ref::<ListArray>() {
        list.value(row)
    } else if let Some(list) = col.as_any().downcast_ref::<LargeListArray>() {
        list.value(row)
    } else {
        return Vec::new();
    };

    let Some(structs) = values.as_any().downcast_ref::<StructArray>() else {
        return Vec::new();
    };
    let ds_col = structs.column_by_name("dataset");
    let rec_col = structs.column_by_name("record_id");
    let conf_col = structs.column_by_name("confidence");

    let mut out = Vec::with_capacity(structs.len());
    for i in 0..structs.len() {
        if structs.is_null(i) {
            continue;
        }
        if let Some(dataset) = ds_col.and_then(|c| get_string_value(c.as_ref(), i)) {
            out.push(OvertureSourceRef {
                dataset,
                record_id: rec_col.and_then(|c| get_string_value(c.as_ref(), i)),
                confidence: conf_col.and_then(|c| get_f64_value(c.as_ref(), i)),
            });
        }
    }
    out
}

fn get_string_value(col: &dyn Array, row: usize) -> Option<String> {
    if col.is_null(row) {
        return None;
    }
    if let Some(a) = col.as_any().downcast_ref::<StringArray>() {
        return Some(a.value(row).to_owned());
    }
    if let Some(a) = col.as_any().downcast_ref::<LargeStringArray>() {
        return Some(a.value(row).to_owned());
    }
    if let Some(a) = col.as_any().downcast_ref::<StringViewArray>() {
        return Some(a.value(row).to_owned());
    }
    None
}

fn get_binary_value(col: &dyn Array, row: usize) -> Option<&[u8]> {
    if col.is_null(row) {
        return None;
    }
    if let Some(a) = col.as_any().downcast_ref::<BinaryArray>() {
        return Some(a.value(row));
    }
    if let Some(a) = col.as_any().downcast_ref::<LargeBinaryArray>() {
        return Some(a.value(row));
    }
    if let Some(a) = col.as_any().downcast_ref::<BinaryViewArray>() {
        return Some(a.value(row));
    }
    None
}

fn get_f64_value(col: &dyn Array, row: usize) -> Option<f64> {
    if col.is_null(row) {
        return None;
    }
    if let Some(a) = col.as_any().downcast_ref::<Float64Array>() {
        let v = a.value(row);
        return v.is_finite().then_some(v);
    }
    if let Some(a) = col.as_any().downcast_ref::<Float32Array>() {
        let v = f64::from(a.value(row));
        return v.is_finite().then_some(v);
    }
    if let Some(a) = col.as_any().downcast_ref::<Int32Array>() {
        return Some(f64::from(a.value(row)));
    }
    if let Some(a) = col.as_any().downcast_ref::<Int64Array>() {
        return Some(a.value(row) as f64);
    }
    None
}

fn get_i32_value(col: &dyn Array, row: usize) -> Option<i32> {
    if col.is_null(row) {
        return None;
    }
    if let Some(a) = col.as_any().downcast_ref::<Int32Array>() {
        return Some(a.value(row));
    }
    if let Some(a) = col.as_any().downcast_ref::<Int64Array>() {
        return i32::try_from(a.value(row)).ok();
    }
    None
}
